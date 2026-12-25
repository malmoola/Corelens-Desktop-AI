/**
 * The devices of the page whose names have room to grow zoomed out
 * (`namesWithRoom`). The canvas says which; each device asks for its own,
 * and is drawn again only when its answer changes. How much larger they are
 * is one property of the canvas (`--cv-name-k`), set with the zoom's other
 * steps.
 */
let growing: ReadonlySet<string> = new Set();
const listeners = new Set<() => void>();

export const nameGrows = (id: string): boolean => growing.has(id);

export function setGrowingNames(next: ReadonlySet<string>): void {
  if (next.size === growing.size && [...next].every((id) => growing.has(id))) return;
  growing = next;
  for (const l of listeners) l();
}

export function subscribeNameGrowth(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
