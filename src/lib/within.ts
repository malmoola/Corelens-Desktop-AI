/**
 * A wait that has an end.
 *
 * Whatever is asked of the backend may never be answered: a command held
 * behind a lock, a session that has stopped listening. Where the answer
 * does not decide what happens next, the wait for it is given a time.
 */

/** `asked`, or `otherwise` if it has not answered within `ms`. Rejects as
 *  `asked` does. The timer goes with whichever comes first. */
export function within<T>(asked: Promise<T>, ms: number, otherwise: T): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const late = setTimeout(() => resolve(otherwise), ms);
    asked.then(resolve, reject).finally(() => clearTimeout(late));
  });
}
