import { useRef } from 'react';

/**
 * A value handed back as the one from the render before, while `same` says
 * the new one is no different.
 *
 * What is worked out from the page's devices is worked out again whenever
 * one of them is selected or moved, and usually comes out saying what it
 * said before: the same names, the same ids, the same links. Passed on as a
 * new object it makes everything downstream work again too. Held to the old
 * object, what depends on it is left alone.
 */
export function useSteady<T>(value: T, same: (a: T, b: T) => boolean): T {
  const kept = useRef(value);
  /* eslint-disable react-hooks/refs -- keeps the previous result so its identity stays stable across renders */
  if (kept.current !== value && !same(kept.current, value)) kept.current = value;
  return kept.current;
  /* eslint-enable react-hooks/refs */
}

/** Two lists hold the very same items in the same order. */
export function sameItems<T>(a: readonly T[], b: readonly T[]): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

/** Two maps hold the same values under the same keys, in the same order. */
export function sameMap<K, V>(a: ReadonlyMap<K, V>, b: ReadonlyMap<K, V>): boolean {
  if (a === b) return true;
  if (a.size !== b.size) return false;
  const other = b.entries();
  for (const [k, v] of a) {
    const next = other.next().value as [K, V];
    if (next[0] !== k || next[1] !== v) return false;
  }
  return true;
}

/** Two sets hold the same members, in the same order. */
export function sameSet<T>(a: ReadonlySet<T>, b: ReadonlySet<T>): boolean {
  if (a === b) return true;
  if (a.size !== b.size) return false;
  const other = b.values();
  for (const x of a) if (other.next().value !== x) return false;
  return true;
}
