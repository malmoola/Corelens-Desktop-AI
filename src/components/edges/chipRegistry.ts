/**
 * Where every link wants its port chips, so they can be pushed apart.
 *
 * A link only knows its own chips, and the overlaps worth fixing are
 * between links: two cables leaving neighbouring ports, or one device's chip
 * reaching the next one's. Each link registers where it would put its chips
 * left alone, and reads back where they go once all of them have been pushed
 * apart in one pass. What is registered is never the pushed position, so a
 * chip moving cannot set the others moving.
 *
 * As with the paths, subscribers hear after a short quiet period, and the
 * pass is worked out once per settled version, by whichever link asks first.
 */
import { pushChips, type ChipBox } from '../../lib/portLabels';

const chips = new Map<string, ChipBox>();
/** The devices on the page, which chips keep off. */
let obstacles: readonly { x: number; y: number; w: number; h: number }[] = [];

/** The devices chips keep off, by their middle and size; given by the
 *  canvas when the page's shape changes. The same boxes handed again, as a
 *  selection hands them, change nothing. Boxes that did change are pushed
 *  round once the register settles, as a chip that moved is: the frame that
 *  moved a device does not also work out every chip on the page. */
export function setChipObstacles(next: readonly { x: number; y: number; w: number; h: number }[]): void {
  if (next === obstacles) return;
  const unchanged =
    next.length === obstacles.length &&
    next.every((b, i) => {
      const o = obstacles[i]!;
      return b.x === o.x && b.y === o.y && b.w === o.w && b.h === o.h;
    });
  obstacles = next;
  if (unchanged) return;
  scheduleNotify();
}
const listeners = new Set<() => void>();
let timer: ReturnType<typeof setTimeout> | null = null;
let version = 0;
let pushedAt = -1;
let pushed = new Map<string, Pushed>();

const QUIET_MS = 90;

function scheduleNotify(): void {
  if (timer) clearTimeout(timer);
  timer = setTimeout(() => {
    timer = null;
    version += 1;
    for (const l of listeners) l();
  }, QUIET_MS);
}

// The same track is told from what it was worked out from where a chip
// says (`from`): reading the tracks to compare them would work each out.
const sameTrack = (a: ChipBox, b: ChipBox) => (a.from || b.from ? a.from === b.from : a.track === b.track);
const same = (a: ChipBox | undefined, b: ChipBox) =>
  !!a && a.x === b.x && a.y === b.y && a.w === b.w && a.h === b.h && a.ux === b.ux && a.uy === b.uy && a.fixed === b.fixed && sameTrack(a, b);

/** How far a chip is moved from where it would rest, and whether it found
 *  no free place on its link and is not drawn. */
export interface Pushed {
  dx: number;
  dy: number;
  hidden?: true;
}

export function registerChip(c: ChipBox): void {
  if (same(chips.get(c.key), c)) return;
  chips.set(c.key, c);
  scheduleNotify();
}

export function forgetChip(key: string): void {
  if (!chips.delete(key)) return;
  scheduleNotify();
}

export function chipVersion(): number {
  return version;
}

/** Whether chips have moved since the links were last told where they go. */
export function chipsPending(): boolean {
  return timer !== null;
}

export function subscribeChips(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** How far a chip is pushed to clear the others, as of the last settled
 *  register. An offset rather than a place, so a chip whose device is
 *  being dragged follows it at once instead of waiting for the register to
 *  settle; the offset itself catches up when it does. */
export function chipPush(key: string): Pushed {
  if (pushedAt !== version) {
    pushed = new Map();
    for (const [k, at] of pushChips([...chips.values()], obstacles)) {
      const c = chips.get(k)!;
      if (at.hidden) pushed.set(k, { dx: 0, dy: 0, hidden: true });
      else if (at.x !== c.x || at.y !== c.y) pushed.set(k, { dx: at.x - c.x, dy: at.y - c.y });
    }
    pushedAt = version;
  }
  return pushed.get(key) ?? NONE;
}

const NONE: Pushed = { dx: 0, dy: 0 };

/** Both of a link's chip offsets as one string — something a link can
 *  subscribe to and hear about only when its own chips are pushed somewhere
 *  new. */
export function chipPushKey(edgeId: string): string {
  const s = chipPush(`${edgeId}:s`);
  const t = chipPush(`${edgeId}:t`);
  return s === NONE && t === NONE ? '' : `${s.dx},${s.dy},${s.hidden ?? ''};${t.dx},${t.dy},${t.hidden ?? ''}`;
}

/** Test seam: the register is module state. */
export function resetChips(): void {
  chips.clear();
  obstacles = [];
  pushed = new Map();
  pushedAt = -1;
  if (timer) clearTimeout(timer);
  timer = null;
  version = 0;
}
