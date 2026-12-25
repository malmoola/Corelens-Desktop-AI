import type { CaptionPlace } from '../../lib/areaCaption';

/** Where each area of the page says its name in Blueprint Classic
 *  (`captionPlace`). The canvas works them out; an area asks for its own,
 *  and is drawn again only when its answer changes. */
let places: ReadonlyMap<string, CaptionPlace> = new Map();
const listeners = new Set<() => void>();

export const areaCaptionOf = (id: string): CaptionPlace => places.get(id) ?? 'bottom-left';

export function setAreaCaptions(next: ReadonlyMap<string, CaptionPlace>): void {
  if (next.size === places.size && [...next].every(([id, p]) => places.get(id) === p)) return;
  places = next;
  for (const l of listeners) l();
}

export function subscribeAreaCaptions(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
