/**
 * A device's drawing as a bitmap, made once per drawing and size and shared
 * by every device that shows it.
 *
 * A drawing somebody chose for a device is an SVG kept in the document as a
 * data URL. Shown in an `<img>`, the engine draws its vectors again each
 * time anything near it is painted: a few hundred curves and a dozen
 * gradients per device, for every device a moving link passes. Here the
 * drawing is drawn once onto a canvas at the size it is shown at and the
 * devices show that picture, which the engine keeps decoded and shares.
 *
 * - Sizes are a few fixed steps (`ART_TIERS`); a device takes the smallest
 *   that is not smaller than it is drawn, so a picture is never stretched.
 *   Larger than the largest step, a device shows the vector itself: that
 *   close, only a handful are in sight.
 * - The pictures are bounded (`ART_BUDGET_BYTES`, by their pixels). Those no
 *   device shows any more go first, the one unused longest before the
 *   others; when everything kept is in use, a new one is not made and its
 *   devices show the vector.
 * - The document, the exports and paper are never given the picture: the
 *   vector stays what a device has, and printing shows it (`setArtScale`
 *   with `ART_VECTOR`).
 */
import { useEffect, useState, useSyncExternalStore } from 'react';

/** The longest side of a picture, in device pixels. */
export const ART_TIERS = [64, 128, 256, 512, 1024] as const;
/** What the pictures may hold together, counted as four bytes a pixel. */
export const ART_BUDGET_BYTES = 96 * 1024 * 1024;
/** The scale at which every device shows its vector: paper. */
export const ART_VECTOR = Infinity;

/** The step a drawing shown `px` device pixels across is drawn at; null
 *  when it is shown larger than any step, and the vector is used. */
export function artTier(px: number): number | null {
  if (!Number.isFinite(px)) return null;
  for (const tier of ART_TIERS) if (px <= tier + 0.5) return tier;
  return null;
}

/** The scale a zoom and a screen's pixel ratio come to, rounded up to a
 *  quarter of a doubling: it changes a few times across a zoom, not on
 *  every notch, and is never smaller than the true one. */
export function artScaleStep(zoom: number, pixelRatio: number): number {
  const scale = zoom * pixelRatio;
  if (!(scale > 0) || !Number.isFinite(scale)) return ART_VECTOR;
  return 2 ** (Math.ceil(Math.log2(scale) * 4 - 1e-9) / 4);
}

/** A picture as it was made. */
export interface ArtPicture {
  url: string;
  /** Four bytes for each of its pixels. */
  bytes: number;
  /** Lets go of what `url` holds. */
  revoke: () => void;
}
/** Draws `src` with its longest side `tier` pixels; null when it cannot. */
export type Rasterise = (src: string, tier: number) => Promise<ArtPicture | null>;

interface Entry {
  src: string;
  tier: number;
  picture: ArtPicture | null;
  /** Being drawn, or waiting its turn. */
  pending: boolean;
  /** Counted against the budget from the moment it is asked for. */
  bytes: number;
  refs: number;
  used: number;
  waiting: Set<() => void>;
}

/** The pictures made, who shows them, and what they hold together. */
export class ArtCache {
  private entries = new Map<string, Map<number, Entry>>();
  private total = 0;
  private clock = 0;
  private queue: Entry[] = [];
  private running = 0;

  constructor(
    private rasterise: Rasterise,
    private budget = ART_BUDGET_BYTES,
    /** How many are drawn at once. */
    private atOnce = 2,
  ) {}

  /** The picture of `src` at `tier`, when it is made. */
  urlOf(src: string, tier: number): string | undefined {
    return this.entries.get(src)?.get(tier)?.picture?.url;
  }

  /** A picture of `src` already made at another step, the nearest to
   *  `tier`: what is shown while the one asked for is being made. */
  nearest(src: string, tier: number): string | undefined {
    let best: Entry | undefined;
    for (const e of this.entries.get(src)?.values() ?? []) {
      if (e.picture && (!best || Math.abs(Math.log2(e.tier / tier)) < Math.abs(Math.log2(best.tier / tier)))) best = e;
    }
    return best?.picture?.url;
  }

  /**
   * A device shows `src` at `tier` from now until the function returned is
   * called. `ready` is called when the picture is made, if it was not yet.
   * Returns null when the picture cannot be kept within the budget: the
   * device shows its vector.
   */
  retain(src: string, tier: number, ready: () => void): (() => void) | null {
    let byTier = this.entries.get(src);
    let e = byTier?.get(tier);
    if (!e) {
      const bytes = tier * tier * 4;
      if (!this.makeRoom(bytes)) return null;
      e = { src, tier, picture: null, pending: true, bytes, refs: 0, used: 0, waiting: new Set() };
      if (!byTier) this.entries.set(src, (byTier = new Map()));
      byTier.set(tier, e);
      this.total += bytes;
      this.queue.push(e);
      this.pump();
    }
    const entry = e;
    entry.refs += 1;
    entry.used = ++this.clock;
    if (entry.pending) entry.waiting.add(ready);
    let held = true;
    return () => {
      if (!held) return;
      held = false;
      entry.refs -= 1;
      entry.used = ++this.clock;
      entry.waiting.delete(ready);
    };
  }

  /** How much is kept, and how many pictures. */
  stats(): { bytes: number; pictures: number; pending: number } {
    let pictures = 0;
    let pending = 0;
    for (const byTier of this.entries.values()) for (const e of byTier.values()) { if (e.picture) pictures += 1; if (e.pending) pending += 1; }
    return { bytes: this.total, pictures, pending };
  }

  /** Lets go of pictures nobody shows, the longest unused first, until
   *  `bytes` more fit. False when they do not fit even so. */
  private makeRoom(bytes: number): boolean {
    if (this.total + bytes <= this.budget) return true;
    const idle: Entry[] = [];
    for (const byTier of this.entries.values()) for (const e of byTier.values()) if (e.refs === 0 && !e.pending) idle.push(e);
    idle.sort((a, b) => a.used - b.used);
    for (const e of idle) {
      if (this.total + bytes <= this.budget) break;
      this.drop(e);
    }
    return this.total + bytes <= this.budget;
  }

  private drop(e: Entry): void {
    const byTier = this.entries.get(e.src);
    if (byTier?.get(e.tier) !== e) return;
    byTier.delete(e.tier);
    if (byTier.size === 0) this.entries.delete(e.src);
    this.total -= e.bytes;
    e.picture?.revoke();
    e.picture = null;
  }

  private pump(): void {
    while (this.running < this.atOnce && this.queue.length > 0) {
      const e = this.queue.shift()!;
      this.running += 1;
      void this.rasterise(e.src, e.tier)
        .catch(() => null)
        .then((picture) => {
          this.running -= 1;
          e.pending = false;
          const kept = this.entries.get(e.src)?.get(e.tier) === e;
          if (picture && kept) {
            this.total += picture.bytes - e.bytes;
            e.bytes = picture.bytes;
            e.picture = picture;
          } else {
            // It could not be drawn (or was dropped meanwhile): nothing is
            // kept, and its devices show the vector.
            picture?.revoke();
            if (kept) this.drop(e);
          }
          const told = [...e.waiting];
          e.waiting.clear();
          for (const fn of told) fn();
          this.pump();
        });
    }
  }
}

/** Draws an SVG data URL onto a canvas and keeps it as a PNG the engine
 *  decodes once. Null where there is no canvas, the drawing has no size of
 *  its own, or the engine will not give the pixels back. */
const drawInBrowser: Rasterise = (src, tier) =>
  new Promise((resolve) => {
    if (typeof document === 'undefined' || typeof Image === 'undefined') { resolve(null); return; }
    const img = new Image();
    img.decoding = 'async';
    img.onerror = () => resolve(null);
    img.onload = () => {
      try {
        const w = img.naturalWidth;
        const h = img.naturalHeight;
        if (!(w > 0 && h > 0)) { resolve(null); return; }
        const k = tier / Math.max(w, h);
        const canvas = document.createElement('canvas');
        canvas.width = Math.max(1, Math.round(w * k));
        canvas.height = Math.max(1, Math.round(h * k));
        const ctx = canvas.getContext('2d');
        if (!ctx) { resolve(null); return; }
        ctx.imageSmoothingQuality = 'high';
        ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
        const bytes = canvas.width * canvas.height * 4;
        canvas.toBlob((blob) => {
          if (!blob) { resolve(null); return; }
          const url = URL.createObjectURL(blob);
          resolve({ url, bytes, revoke: () => URL.revokeObjectURL(url) });
        }, 'image/png');
      } catch {
        resolve(null);
      }
    };
    img.src = src;
  });

const cache = new ArtCache(drawInBrowser);

// The scale every device's picture is chosen by: the zoom times the
// screen's pixel ratio, in steps. One value for the page, set by the canvas
// when the view has come to rest.
let scale = 1;
let paper = false;
const scaleListeners = new Set<() => void>();
const tellScale = () => { for (const fn of [...scaleListeners]) fn(); };

/** Sets the scale pictures are chosen by; `ART_VECTOR` for the vector. */
export function setArtScale(next: number): void {
  if (next === scale) return;
  scale = next;
  tellScale();
}
export const artScale = (): number => (paper ? ART_VECTOR : scale);
const subscribeScale = (fn: () => void) => {
  scaleListeners.add(fn);
  return () => { scaleListeners.delete(fn); };
};
// A print started by the engine's own command has no other word of it.
if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
  window.addEventListener('beforeprint', () => { paper = true; tellScale(); });
  window.addEventListener('afterprint', () => { paper = false; tellScale(); });
}

const isVectorArt = (src: string) => src.startsWith('data:image/svg');

/**
 * What a device's `<img>` shows for its drawing `src`, drawn `size` CSS
 * pixels across at a zoom of one: the picture at the step the view asks
 * for once it is made, until then one made at another step, and otherwise
 * the drawing itself.
 */
export function useArtBitmap(src: string | undefined, size: number): string | undefined {
  const vector = src !== undefined && isVectorArt(src);
  const tier = useSyncExternalStore(subscribeScale, () => (vector ? artTier(size * artScale()) : null));
  const [, made] = useState(0);
  useEffect(() => {
    if (!src || tier === null) return;
    const release = cache.retain(src, tier, () => made((n) => n + 1));
    return release ?? undefined;
  }, [src, tier]);
  // Paper and a device drawn larger than any picture take the vector.
  if (!src || !vector || tier === null) return src;
  return cache.urlOf(src, tier) ?? cache.nearest(src, tier) ?? src;
}

/** Resolves when every drawing on the page has loaded what it now shows,
 *  or after `limitMs`: a print waits for the vectors it has switched to. */
export async function artSettled(root: ParentNode = document, limitMs = 3000): Promise<void> {
  const imgs = [...root.querySelectorAll<HTMLImageElement>('img.cv-glyph-art, img.cv-node-image')].filter((img) => !img.complete);
  if (imgs.length === 0) return;
  const all = Promise.all(imgs.map((img) => new Promise<void>((resolve) => {
    img.addEventListener('load', () => resolve(), { once: true });
    img.addEventListener('error', () => resolve(), { once: true });
  })));
  await Promise.race([all, new Promise<void>((resolve) => setTimeout(resolve, limitMs))]);
}
