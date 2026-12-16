/**
 * How much port labels are enlarged at the current zoom, for the links that
 * draw them. Written by the canvas's zoom bands when the zoom crosses one of
 * the steps in `portLabelScale` (and only once a gesture has stopped), so a
 * link re-renders for it only at those crossings, never on every frame.
 */
let scale = 1;
const listeners = new Set<() => void>();

export function portScale(): number {
  return scale;
}

export function setPortScale(next: number): void {
  if (next === scale) return;
  scale = next;
  for (const l of listeners) l();
}

export function subscribePortScale(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
