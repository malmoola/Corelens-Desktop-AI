import { describe, expect, it } from 'vitest';

import { changeEngineSwitch, latestRead } from './SessionEngineSettings';
import type { SessionEngineSwitch } from '../lib/ipc';

/** A promise settled by hand, so the order of answers is the test's to choose. */
function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}
const settle = () => new Promise((r) => setTimeout(r, 0));

/**
 * A backend holding the switch and one OS chosen on Rust. A list read takes
 * what the backend holds when it is asked and answers when the test says so,
 * as two commands taking the same lock can be served in either order.
 */
function backend(on: boolean) {
  const state = { on };
  const reads: { answer: () => void }[] = [];
  const engine = () => (state.on ? 'rust' : 'sidecar');
  const readEngines = () => {
    const d = deferred<string>();
    const seen = engine();
    reads.push({ answer: () => d.resolve(seen) });
    return d.promise;
  };
  return { state, reads, readEngines };
}

describe('the session engine switch and the engine list', () => {
  it('a list read that took the lock before the switch was written does not stand once the write is answered', async () => {
    const b = backend(true);
    let shown = 'rust';
    let sw: SessionEngineSwitch = { on: true, setting: true, variable: null };
    const reload = latestRead(b.readEngines, (v) => { shown = v; }, () => {});
    const write = deferred<SessionEngineSwitch>();

    const done = changeEngineSwitch(sw, false, {
      // The page asks the list again as soon as the switch it shows changes.
      publish: (s) => { const before = sw.on; sw = s; if (s.on !== before) reload(); },
      set: () => write.promise,
      read: () => Promise.resolve(sw),
      reloadEngines: reload,
      fail: () => {},
    });
    // The early read is served first and sees the switch still on.
    expect(b.reads).toHaveLength(1);
    // Then the write lands and is answered.
    b.state.on = false;
    write.resolve({ on: false, setting: false, variable: null });
    await done;
    await settle();
    // The list is asked again after the write, and the early read, answered
    // last, does not overwrite it.
    expect(b.reads).toHaveLength(2);
    b.reads[1]?.answer();
    await settle();
    b.reads[0]?.answer();
    await settle();
    expect(sw.on).toBe(false);
    expect(shown).toBe('sidecar');
  });

  it('a refused write asks the backend for the switch and the list again', async () => {
    const b = backend(true);
    let shown = 'rust';
    let sw: SessionEngineSwitch = { on: true, setting: true, variable: null };
    const reload = latestRead(b.readEngines, (v) => { shown = v; }, () => {});
    const problems: unknown[] = [];
    await changeEngineSwitch(sw, false, {
      publish: (s) => { const before = sw.on; sw = s; if (s.on !== before) reload(); },
      set: () => Promise.reject(new Error('refused')),
      read: () => Promise.resolve({ on: true, setting: true, variable: null }),
      reloadEngines: reload,
      fail: (e) => problems.push(e),
    });
    await settle();
    expect(problems).toHaveLength(1);
    expect(sw.on).toBe(true);
    for (const r of b.reads) r.answer();
    await settle();
    expect(shown).toBe('rust');
  });

  it('only the latest of overlapping list reads is shown, and a failed earlier one is not reported', async () => {
    const first = deferred<number>();
    const second = deferred<number>();
    const queue = [first, second];
    const shown: number[] = [];
    const errors: unknown[] = [];
    const reload = latestRead(() => queue.shift()!.promise, (v) => shown.push(v), (e) => errors.push(e));
    reload();
    reload();
    second.resolve(2);
    await settle();
    first.reject(new Error('late'));
    await settle();
    expect(shown).toEqual([2]);
    expect(errors).toEqual([]);
  });
});
