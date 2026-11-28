/**
 * State a panel keeps while it is not on the screen.
 *
 * A dock panel is unmounted when another tab is shown, and React state goes
 * with it. What a run is doing and what it found are not the panel's: the
 * run goes on in the backend, and its result is the project's until it is
 * applied or dismissed. A value made with `kept` is read with `useKept`
 * just as `useState` is read, written from anywhere with `set()` (a listener
 * that has to hear events with no panel mounted), and let go of when the
 * project is closed, so nothing of one project is there for the next.
 *
 * Never for a password or anything else typed to be used once.
 */
import { useSyncExternalStore } from 'react';

import { onProjectLeft } from './projectLeft';

export interface Kept<T> {
  get: () => T;
  set: (next: T | ((prev: T) => T)) => void;
  /** Tells a reader when the value changes; gives back how to stop. */
  subscribe: (listener: () => void) => () => void;
  /** Back to how a project that has just been opened has it. */
  reset: () => void;
}

const all: Kept<unknown>[] = [];
onProjectLeft(() => {
  for (const k of all) k.reset();
});

/** A value kept for the open project. `make` gives what a project starts with. */
export function kept<T>(make: () => T): Kept<T> {
  let held = false;
  let value: T | undefined;
  const listeners = new Set<() => void>();
  const tell = () => {
    for (const l of [...listeners]) l();
  };
  const get = (): T => {
    if (!held) {
      value = make();
      held = true;
    }
    return value as T;
  };
  const set: Kept<T>['set'] = (next) => {
    const before = get();
    const after = typeof next === 'function' ? (next as (prev: T) => T)(before) : next;
    if (Object.is(before, after)) return;
    value = after;
    tell();
  };
  const subscribe = (listener: () => void) => {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  };
  const handle: Kept<T> = {
    get,
    set,
    subscribe,
    reset: () => {
      if (!held) return;
      held = false;
      value = undefined;
      tell();
    },
  };
  all.push(handle as Kept<unknown>);
  return handle;
}

/** A kept value, read as `useState` is read: the value, and how to change
 *  it. The setter is the same function for the life of the page. */
export function useKept<T>(value: Kept<T>): [T, Kept<T>['set']] {
  return [useSyncExternalStore(value.subscribe, value.get, value.get), value.set];
}
