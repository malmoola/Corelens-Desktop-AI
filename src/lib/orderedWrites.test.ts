import { beforeEach, describe, expect, it, vi } from 'vitest';

import { orderedWrites } from './orderedWrites';

/** A backend that keeps a value when it answers, and answers when told. */
function slowBackend() {
  const kept = new Map<string, unknown>();
  const open: { key: string; value: unknown; answer: () => void; refuse: () => void }[] = [];
  const send = (key: string, value: unknown) =>
    new Promise<void>((resolve, reject) => {
      open.push({
        key,
        value,
        answer: () => { kept.set(key, value); resolve(); },
        refuse: () => reject(new Error('refused')),
      });
    });
  return { kept, open, send };
}
/** Lets everything that is ready to run do so. */
const rest = () => new Promise((r) => setTimeout(r, 0));

describe('writes of one key', () => {
  it('keep the value written last, and never send two at once', async () => {
    const back = slowBackend();
    const writes = orderedWrites<string, string>((k, v) => back.send(k, v));
    const typed = ['192.0.2.2', '192.0.2.23', '192.0.2.231'];
    const done = Promise.all(typed.map((v) => writes.write('seed', v, 'p')));
    expect(back.open.map((w) => w.value)).toEqual(['192.0.2.2']);
    back.open[0]!.answer();
    await rest();
    // The one in between was replaced before it was sent.
    expect(back.open.map((w) => w.value)).toEqual(['192.0.2.2', '192.0.2.231']);
    back.open[1]!.answer();
    await done;
    expect(back.kept.get('seed')).toBe('192.0.2.231');
    expect(writes.busy()).toBe(false);
  });

  it('do not wait for another key, and go on after one that is refused', async () => {
    const back = slowBackend();
    const writes = orderedWrites<string, string>((k, v) => back.send(k, v));
    const first = writes.write('seed', 'a', 'p');
    const other = writes.write('port', '22', 'p');
    const last = writes.write('seed', 'ab', 'p');
    expect(back.open.map((w) => w.key)).toEqual(['seed', 'port']);
    back.open[0]!.refuse();
    await expect(first).rejects.toThrow('refused');
    await rest();
    back.open[1]!.answer();
    back.open[2]!.answer();
    await Promise.all([other, last, writes.settled()]);
    expect(back.kept.get('seed')).toBe('ab');
  });

  it('do not replace one asked for in another scope', async () => {
    const sent: string[] = [];
    const writes = orderedWrites<string, string>(async (_k, v, scope) => { sent.push(`${scope}:${v}`); });
    await Promise.all([writes.write('seed', 'a', 'one'), writes.write('seed', 'ab', 'one'), writes.write('seed', 'x', 'two'), writes.write('seed', 'xy', 'two')]);
    expect(sent).toEqual(['one:a', 'one:ab', 'two:xy']);
  });
});

describe('a stored preference', () => {
  beforeEach(() => vi.resetModules());

  it('is kept as it was typed last when the answers come back out of order, and is read after what is on its way', async () => {
    // Each write is carried out when it is answered; the first takes longest.
    const kept = new Map<string, string | null>();
    const waits = [40, 5, 5, 5];
    vi.stubGlobal('window', { __TAURI_INTERNALS__: {} });
    vi.doMock('@tauri-apps/api/core', () => ({
      invoke: async (cmd: string, args: { key: string; value: string | null }) => {
        if (cmd === 'get_settings') return Object.fromEntries(kept);
        if (cmd !== 'set_setting') return null;
        await new Promise((r) => setTimeout(r, waits.shift() ?? 0));
        kept.set(args.key, args.value);
        return null;
      },
    }));
    const { ipc, isDesktop } = await import('./ipc');
    expect(isDesktop).toBe(true);
    for (const seed of ['192.0.2.2', '192.0.2.23']) void ipc.setSetting('scanSeed', seed);
    expect((await ipc.getSettings()).scanSeed).toBe('192.0.2.23');
    await new Promise((r) => setTimeout(r, 60));
    expect(kept.get('scanSeed')).toBe('192.0.2.23');
    vi.unstubAllGlobals();
    vi.doUnmock('@tauri-apps/api/core');
  });
});
