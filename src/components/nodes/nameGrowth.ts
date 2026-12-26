/**
 * How each device's name is written while the view is far enough out for
 * names to grow (`nameRooms`): whole, or on one line of the room it has.
 * The canvas says which; each device asks for its own, and is drawn again
 * only when its answer changes. How much larger they are is one property of
 * the canvas (`--cv-name-k`), set with the zoom's other steps, and kept
 * here for the names that are cut by it.
 */
let rooms: ReadonlyMap<string, number> = new Map();
let scale = 1;
const listeners = new Set<() => void>();

/** 0 for a name left its own size, `Infinity` for one grown whole, else the
 *  width of the one line it is written on. */
export const nameRoomOf = (id: string): number => rooms.get(id) ?? 0;

/** How much larger the grown names are. */
export const nameGrowthScale = (): number => scale;

export function setNameRooms(next: ReadonlyMap<string, number>, k: number): void {
  if (k === scale && next.size === rooms.size && [...next].every(([id, room]) => rooms.get(id) === room)) return;
  rooms = next;
  scale = k;
  for (const l of listeners) l();
}

export function subscribeNameGrowth(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
