/**
 * Answers that keep their identity while they say the same thing.
 *
 * The store replaces a page's list of devices on every write to it: a click
 * that selects one, a device moved, a letter typed. A reader that takes the
 * list from a selector is drawn again each time, whether or not the part of
 * it that reader shows has changed. These hand back the answer given last
 * time while the new one matches it, so a selector built on one returns the
 * same thing and its reader is left alone.
 *
 * Each list is looked at once: the answer for it is kept by the list itself,
 * so every reader after the first gets it without comparing again, and so
 * does every later store write that leaves the list as it is.
 */

/** A list handed back as the last one given, while `same` holds for every
 *  item in turn. The list returned may be an older one: read from it only
 *  what `same` compares. */
export function steadyList<T>(same: (a: T, b: T) => boolean): (items: readonly T[]) => readonly T[] {
  const answers = new WeakMap<readonly T[], readonly T[]>();
  let last: readonly T[] | null = null;
  return (items) => {
    const known = answers.get(items);
    if (known) return known;
    const was = last;
    const out = was !== null && was.length === items.length && items.every((item, i) => same(item, was[i]!)) ? was : items;
    last = out;
    answers.set(items, out);
    return out;
  };
}

/** Something worked out from a list, once per list, and handed back as the
 *  last answer while `same` says the new one is no different. */
export function steadyFrom<T, R>(work: (items: readonly T[]) => R, same: (a: R, b: R) => boolean): (items: readonly T[]) => R {
  const answers = new WeakMap<readonly T[], { value: R }>();
  let last: { value: R } | null = null;
  return (items) => {
    const known = answers.get(items);
    if (known) return known.value;
    const now = work(items);
    const out = last !== null && same(last.value, now) ? last : { value: now };
    last = out;
    answers.set(items, out);
    return out.value;
  };
}

/** Two lists of plain values hold the same ones in the same order. */
export function sameValues<T>(a: readonly T[], b: readonly T[]): boolean {
  return a === b || (a.length === b.length && a.every((x, i) => Object.is(x, b[i])));
}
