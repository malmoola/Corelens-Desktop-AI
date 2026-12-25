/**
 * Writes of one kept value, one at a time, in the order they were asked.
 *
 * A form that is kept as it is typed writes at every key. Sent without
 * waiting, two writes of one field are two messages, and nothing says the
 * second is carried out second: the field was then kept as it was a key
 * before it was finished. Here the next write of a key starts when the one
 * before it has ended, and of the values that came meanwhile only the last
 * is written, since each replaces the one before it.
 */
interface Waiting<S, V> {
  scope: S;
  value: V;
  done: { resolve: () => void; reject: (e: unknown) => void }[];
}

export interface OrderedWrites<S, V> {
  /** Writes `value` once every earlier write of `key` has ended. Ends when
   *  that value, or a later one that replaced it before it was sent, is
   *  written. */
  write(key: string, value: V, scope: S): Promise<void>;
  /** Ends when every write asked for so far has. */
  settled(): Promise<void>;
  /** Whether a write is under way or waiting. */
  busy(): boolean;
}

/** `scope` is what a write belongs to besides its key (the project open when
 *  it was asked): a value never replaces one of another scope, which is
 *  sent, in its turn, as it was asked. */
export function orderedWrites<S, V>(send: (key: string, value: V, scope: S) => Promise<void>): OrderedWrites<S, V> {
  const waiting = new Map<string, Waiting<S, V>[]>();
  const running = new Map<string, Promise<void>>();

  const run = async (key: string, queue: Waiting<S, V>[]) => {
    for (let next = queue.shift(); next; next = queue.shift()) {
      try {
        await send(key, next.value, next.scope);
        next.done.forEach((d) => d.resolve());
      } catch (e) {
        // One refused write does not hold back the ones after it.
        const refused = next;
        refused.done.forEach((d) => d.reject(e));
      }
    }
    waiting.delete(key);
    running.delete(key);
  };

  return {
    write(key, value, scope) {
      return new Promise<void>((resolve, reject) => {
        const queue = waiting.get(key);
        const last = queue?.[queue.length - 1];
        if (last && last.scope === scope) {
          last.value = value;
          last.done.push({ resolve, reject });
          return;
        }
        const entry = { scope, value, done: [{ resolve, reject }] };
        if (queue) {
          queue.push(entry);
          return;
        }
        const fresh = [entry];
        waiting.set(key, fresh);
        running.set(key, run(key, fresh));
      });
    },
    async settled() {
      await Promise.all([...running.values()]);
    },
    busy: () => running.size > 0,
  };
}
