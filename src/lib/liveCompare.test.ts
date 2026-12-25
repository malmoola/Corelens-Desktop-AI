import { beforeEach, describe, expect, it, vi } from 'vitest';

import { ipc, type CaptureHistoryRow, type CompareLiveInput, type KeptCapture, type LiveComparison } from './ipc';
import {
  NEVER, closeLiveCompare, compareWithDevice, deviceFor, keepAnswer, liveCompare, runBefore, whyNot, whyNotText,
} from './liveCompare';
import { stampMs, stampOf } from './stamp';
import { projectLeft } from './projectLeft';
import { readText } from './sourceText.fixture';

const row = (over: Partial<CaptureHistoryRow> = {}): CaptureHistoryRow => ({
  file: '20260102-090000-running-config-CORE-SW1-192.0.2.10-2026-01-02.txt',
  stamp: '20260102-090000',
  kind: 'running-config',
  bytes: 2048,
  previous: null,
  changed: null,
  notAgain: null,
  address: '192.0.2.10',
  ...over,
});

const listed = [
  { name: 'CORE-SW1', address: '192.0.2.10', site: 'HQ' },
  { name: 'Edge FW (lab)', address: '192.0.2.20', site: 'HQ' },
  { name: 'Switch', address: '192.0.2.31', site: '' },
  { name: 'Switch', address: '192.0.2.32', site: '' },
];

describe('which device a capture is asked of', () => {
  it('is the one at the address the capture names, whatever it is called now', () => {
    expect(deviceFor('OLD-NAME', row({ address: '192.0.2.10' }), listed)?.name).toBe('CORE-SW1');
  });

  it('is the one called what the folder is called, where the capture names no address or one no longer listed', () => {
    expect(deviceFor('CORE-SW1', row({ address: null }), listed)?.address).toBe('192.0.2.10');
    expect(deviceFor('core-sw1', row({ address: '198.51.100.9' }), listed)?.address).toBe('192.0.2.10');
    // A folder spells a name as a file system allows.
    expect(deviceFor('Edge-FW-lab', row({ address: null }), listed)?.address).toBe('192.0.2.20');
  });

  it('is nobody when no listed device has its address or its name, or two share the name', () => {
    expect(deviceFor('GONE-SW', row({ address: '198.51.100.9' }), listed)).toBeNull();
    expect(deviceFor('Switch', row({ address: null }), listed)).toBeNull();
    // Two of one name are still told apart by the address in the capture.
    expect(deviceFor('Switch', row({ address: '192.0.2.32' }), listed)?.address).toBe('192.0.2.32');
    expect(deviceFor('CORE-SW1', row(), [])).toBeNull();
  });
});

describe('why a capture cannot be compared with its device', () => {
  const ready = { login: true, viewOnly: false, running: false };
  const device = listed[0]!;

  it('can be when its command can be asked again, its device is listed and the form has a login', () => {
    expect(whyNot(row(), device, ready)).toBeNull();
  });

  it('says what the capture itself lacks before anything about the form', () => {
    for (const notAgain of ['session', 'unnamed', 'noCommands', 'tooManyCommands'] as const) {
      expect(whyNot(row({ notAgain }), device, { login: false, viewOnly: true, running: true })).toBe(notAgain);
      expect(NEVER.has(notAgain)).toBe(true);
    }
    expect(whyNot(row(), null, ready)).toBe('noDevice');
    expect(NEVER.has('noDevice')).toBe(true);
  });

  it('says how the form stands otherwise: view only, one already running, no login', () => {
    expect(whyNot(row(), device, { ...ready, viewOnly: true, running: true, login: false })).toBe('viewOnly');
    expect(whyNot(row(), device, { ...ready, running: true, login: false })).toBe('running');
    expect(whyNot(row(), device, { ...ready, login: false })).toBe('noLogin');
    for (const why of ['viewOnly', 'running', 'noLogin'] as const) expect(NEVER.has(why)).toBe(false);
  });

  it('names the most commands a device is asked again at once as the backend holds it, in the row and in the guide', () => {
    const most = /pub const MAX_REREAD_COMMANDS: usize = (\d+);/.exec(readText(new URL('../../crates/corelens-discover/src/capture.rs', import.meta.url)))?.[1];
    expect(most).toBeDefined();
    expect(whyNotText('tooManyCommands')).toContain(`more than ${most} commands`);
    const guide = readText(new URL('../../docs/USER_GUIDE.md', import.meta.url)).replace(/\s+/g, ' ');
    expect(guide).toContain(`a show-commands file that names no command or more than ${most} of them`);
  });

  it('has words for every reason', () => {
    const all = ['session', 'unnamed', 'noCommands', 'tooManyCommands', 'noDevice', 'viewOnly', 'running', 'noLogin'] as const;
    const said = all.map(whyNotText);
    for (const text of said) expect(text.length).toBeGreaterThan(20);
    expect(new Set(said).size).toBe(all.length);
  });
});

describe('the run before, and a capture\'s stamp', () => {
  it('finds the run taken before a run, and none before the oldest', () => {
    const runs = [{ stamp: '20260103-090000', previous: '20260102-090000' }, { stamp: '20260102-090000', previous: '20260101-090000' }, { stamp: '20260101-090000', previous: null }];
    expect(runBefore(runs, '20260103-090000')?.stamp).toBe('20260102-090000');
    expect(runBefore(runs, '20260102-090000')?.stamp).toBe('20260101-090000');
    expect(runBefore(runs, '20260101-090000')).toBeNull();
    expect(runBefore(runs, '')).toBeNull();
    expect(runBefore([], '20260103-090000')).toBeNull();
  });

  // The access switches, then the core, then the access switches again.
  it('passes over a run of other devices, and finds none where every earlier run is of others', () => {
    const runs = [
      { stamp: '20260103-090000', previous: '20260101-090000' },
      { stamp: '20260102-090000', previous: null },
      { stamp: '20260101-090000', previous: null },
    ];
    expect(runBefore(runs, '20260103-090000')?.stamp).toBe('20260101-090000');
    expect(runBefore(runs, '20260102-090000')).toBeNull();
  });

  it('reads a stamp back to the moment it names, and nothing else', () => {
    const at = new Date(2026, 0, 3, 9, 5, 7);
    expect(stampMs(stampOf(at))).toBe(at.getTime());
    for (const no of ['', '20260103', '20260103-0905', 'x20260103-090507', '20260103-090507.txt']) expect(stampMs(no)).toBeNull();
  });

  it('stamps a moment as a capture is stamped', () => {
    expect(stampOf(new Date(2026, 0, 2, 3, 4, 5))).toBe('20260102-030405');
    expect(stampOf(new Date(2026, 11, 31, 23, 59, 59))).toBe('20261231-235959');
  });
});

describe('a comparison with a device, kept while the panel is away', () => {
  const input: CompareLiveInput = { device: 'CORE-SW1', filename: row().file, address: '192.0.2.10', port: 22, credentialId: 'cred-ssh' };
  const typed = { username: '', password: '' };
  const result = (id: string): LiveComparison => ({
    id, device: 'CORE-SW1', filename: row().file, name: 'CORE-SW1', address: '192.0.2.10', kind: 'running-config',
    commands: ['show running-config'], stamp: '20260103-090000', endsEarly: false, over: 'ssh', notes: [],
    diff: { added: 1, removed: 0, approximate: false, hunks: [] },
  });
  const written: KeptCapture = { device: 'CORE-SW1', file: 'kept.txt', path: '/backups/CORE-SW1/kept.txt', bytes: 2100, unchanged: false, endsEarly: false };
  let discard: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    vi.restoreAllMocks();
    projectLeft();
    discard = vi.spyOn(ipc, 'discardLiveCapture').mockResolvedValue(undefined);
  });

  it('is running while the device is asked, then holds the difference and the id of the answer', async () => {
    let answer!: (c: LiveComparison) => void;
    const ask = vi.spyOn(ipc, 'compareCaptureLive').mockReturnValue(new Promise((r) => { answer = r; }));
    const asked = compareWithDevice(input, typed);
    expect(liveCompare.get()).toEqual({ phase: 'running', device: 'CORE-SW1', file: row().file, address: '192.0.2.10' });
    answer(result('answer-1'));
    await asked;
    expect(liveCompare.get()).toMatchObject({ phase: 'done', kept: null, keeping: false, result: { id: 'answer-1' } });
    // Asked once, with the form's login and a stamp of its own.
    expect(ask).toHaveBeenCalledTimes(1);
    expect(ask.mock.calls[0]![0]).toEqual(input);
    expect(ask.mock.calls[0]![2]).toMatch(/^\d{8}-\d{6}$/);
    expect(discard).not.toHaveBeenCalled();
  });

  it('says why when the backend refuses or the device does not answer', async () => {
    vi.spyOn(ipc, 'compareCaptureLive').mockRejectedValue(new Error('The device refused the login: 192.0.2.10 rejected the credentials. Nothing was compared.'));
    await compareWithDevice(input, typed);
    expect(liveCompare.get()).toMatchObject({ phase: 'failed', file: row().file, message: expect.stringContaining('refused the login') });
    closeLiveCompare();
    expect(liveCompare.get()).toEqual({ phase: 'idle' });
  });

  it('keeps the answer once, and says so', async () => {
    vi.spyOn(ipc, 'compareCaptureLive').mockResolvedValue(result('answer-2'));
    const keep = vi.spyOn(ipc, 'keepLiveCapture').mockResolvedValue(written);
    await compareWithDevice(input, typed);
    expect(await keepAnswer()).toEqual(written);
    expect(keep).toHaveBeenCalledWith('answer-2');
    expect(liveCompare.get()).toMatchObject({ phase: 'done', kept: written, keeping: false });
    // Kept: a second press writes nothing, and closing lets go of nothing.
    expect(await keepAnswer()).toBeNull();
    expect(keep).toHaveBeenCalledTimes(1);
    closeLiveCompare();
    expect(discard).not.toHaveBeenCalled();
  });

  it('leaves the answer to be kept again when keeping fails', async () => {
    vi.spyOn(ipc, 'compareCaptureLive').mockResolvedValue(result('answer-3'));
    const keep = vi.spyOn(ipc, 'keepLiveCapture').mockRejectedValueOnce(new Error('The capture was not written: the folder is read-only.'));
    await compareWithDevice(input, typed);
    expect(await keepAnswer()).toBeNull();
    expect(liveCompare.get()).toMatchObject({ phase: 'done', kept: null, keeping: false, keepProblem: expect.stringContaining('not written') });
    keep.mockResolvedValueOnce(written);
    expect(await keepAnswer()).toEqual(written);
    expect(liveCompare.get()).toMatchObject({ kept: written, keepProblem: null });
  });

  it('lets go of an answer that is closed, or replaced, without being kept', async () => {
    const ask = vi.spyOn(ipc, 'compareCaptureLive').mockResolvedValueOnce(result('answer-4')).mockResolvedValueOnce(result('answer-5'));
    await compareWithDevice(input, typed);
    await compareWithDevice(input, typed);
    expect(discard).toHaveBeenCalledWith('answer-4');
    closeLiveCompare();
    expect(discard).toHaveBeenCalledWith('answer-5');
    expect(discard).toHaveBeenCalledTimes(2);
    expect(ask).toHaveBeenCalledTimes(2);
    expect(liveCompare.get()).toEqual({ phase: 'idle' });
  });

  it('cannot be closed while the device is being asked', () => {
    vi.spyOn(ipc, 'compareCaptureLive').mockReturnValue(new Promise(() => {}));
    void compareWithDevice(input, typed);
    closeLiveCompare();
    expect(liveCompare.get().phase).toBe('running');
  });

  it('drops an answer that arrives after the project was closed', async () => {
    let answer!: (c: LiveComparison) => void;
    vi.spyOn(ipc, 'compareCaptureLive').mockReturnValue(new Promise((r) => { answer = r; }));
    const asked = compareWithDevice(input, typed);
    projectLeft();
    expect(liveCompare.get()).toEqual({ phase: 'idle' });
    answer(result('answer-6'));
    await asked;
    // Nothing of the closed project is shown, and its answer is let go.
    expect(liveCompare.get()).toEqual({ phase: 'idle' });
    expect(discard).toHaveBeenCalledWith('answer-6');
  });

  it('never keeps what was typed as a login', async () => {
    vi.spyOn(ipc, 'compareCaptureLive').mockResolvedValue(result('answer-7'));
    await compareWithDevice({ ...input, credentialId: undefined }, { username: 'reader', password: 'not-a-real-password' });
    expect(JSON.stringify(liveCompare.get())).not.toContain('not-a-real-password');
    expect(JSON.stringify(liveCompare.get())).not.toContain('reader');
  });
});
