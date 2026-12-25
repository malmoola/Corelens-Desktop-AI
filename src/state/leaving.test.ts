/**
 * The window does not go over unsaved work.
 *
 * Closed a moment after a change, the window used to go at once: the
 * autosave waits for a pause, nothing was asked, and the next opening had
 * nothing to offer. Now the page is asked first, and answers.
 */
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { confirmInApp } from '../lib/ask';
import { ipc } from '../lib/ipc';
import { emptyDocument, SAVE_LIMIT_MS, useStore } from './store';
import { answerLeaving } from './leaving';

const meta = { id: 'p-go', name: 'Harbour Annex', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
const slotKey = 'corelens.recovery.p-go';
const s = () => useStore.getState();

const kept = new Map<string, string>();
const standIn = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) };
const had = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
beforeAll(() => Object.defineProperty(globalThis, 'localStorage', { value: standIn, configurable: true }));
afterAll(() => {
  if (had) Object.defineProperty(globalThis, 'localStorage', had);
  else delete (globalThis as { localStorage?: unknown }).localStorage;
});

let said: { turn: number; said: string }[] = [];
let question: string | null = null;
/** The page's own question, as it is asked: answered by `answers`, or left. */
let answers: boolean | null = null;
/** What the tests leave unanswered, settled when each is over: the page
 *  waits for one write, and for one question, at a time. */
const owed: (() => void)[] = [];
const untilTheEnd = <T>(value: T) => new Promise<T>((r) => void owed.push(() => r(value)));
vi.mock('../lib/ask', async (original) => {
  const real = await original<typeof import('../lib/ask')>();
  return { ...real, confirmInApp: vi.fn(real.confirmInApp) };
});

beforeEach(() => {
  vi.useFakeTimers();
  said = [];
  question = null;
  answers = null;
  kept.clear();
  vi.mocked(confirmInApp).mockImplementation(async (message) => {
    question = message;
    if (answers === null) return untilTheEnd(false);
    return answers;
  });
  vi.spyOn(ipc, 'leavingAnswer').mockImplementation(async (turn, what) => void said.push({ turn, said: what }));
  vi.spyOn(ipc, 'saveProject').mockResolvedValue(null);
  vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
  vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
  vi.spyOn(ipc, 'releaseProjectLock').mockResolvedValue();
  vi.spyOn(ipc, 'sshCloseAll').mockResolvedValue(0);
  useStore.setState({ viewOnly: false, meta, doc: emptyDocument(), dirty: false, saveConflict: null, recovery: null, leaving: null, statusMessage: null });
});
afterEach(async () => {
  for (const settle of owed.splice(0)) settle();
  await vi.advanceTimersByTimeAsync(60_000);
  useStore.setState({ viewOnly: false, meta: null, dirty: false, saveConflict: null, leaving: null });
  vi.useRealTimers();
  vi.restoreAllMocks();
});
const written = () => vi.mocked(ipc.saveProject).mock.calls.map(([p]) => (p.document as { pages: { name: string }[] }).pages.map((x) => x.name));

describe('the window closed with a change not saved yet', () => {
  it('is saved first, and then goes', async () => {
    let finish: () => void = () => undefined;
    vi.spyOn(ipc, 'saveProject').mockImplementation(() => new Promise<null>((r) => { finish = () => r(null); }));
    s().addPage('Drawn a second ago');
    const going = answerLeaving({ turn: 1, why: 'close' });
    // Before anything else: a process ended now still offers the work.
    expect(kept.get(slotKey) ?? '', 'no copy for recovery').toContain('Drawn a second ago');
    expect(s().leaving, 'the page can still be drawn on').toBe('close');
    await vi.advanceTimersByTimeAsync(300);
    expect(said, 'let go before it was saved').toEqual([]);
    finish();
    await going;
    expect(written()[0]).toContain('Drawn a second ago');
    expect(said).toEqual([{ turn: 1, said: 'go' }]);
    expect(kept.has(slotKey), 'saved, there is nothing to recover').toBe(false);
  });

  it.each(['close', 'quit', 'update', 'goBack'] as const)('is saved the same way for %s', async (why) => {
    s().addPage('Drawn');
    await answerLeaving({ turn: 4, why });
    expect(written()).toHaveLength(1);
    expect(said).toEqual([{ turn: 4, said: 'go' }]);
    // What the window says next, and that going back says it itself.
    expect(s().leaving).toBe(why === 'update' ? 'installing' : why === 'goBack' ? null : why);
  });

  it('takes what was typed or drawn during the save as well', async () => {
    vi.spyOn(ipc, 'saveProject').mockImplementationOnce(async () => {
      s().addPage('Drawn during the save');
      return null;
    }).mockResolvedValue(null);
    s().addPage('Drawn');
    await answerLeaving({ turn: 1, why: 'close' });
    expect(written().at(-1)).toContain('Drawn during the save');
    expect(said).toEqual([{ turn: 1, said: 'go' }]);
  });

  it('with nothing unsaved goes at once and saves nothing', async () => {
    await answerLeaving({ turn: 1, why: 'close' });
    expect(ipc.saveProject).not.toHaveBeenCalled();
    expect(said).toEqual([{ turn: 1, said: 'go' }]);
  });
});

describe('a save that fails, or does not end, as the window closes', () => {
  it('asks, with the reason, and keeps the window open when told to', async () => {
    vi.spyOn(ipc, 'saveProject').mockRejectedValue('the disk is full.');
    answers = false;
    s().addPage('Drawn');
    await answerLeaving({ turn: 2, why: 'close' });
    expect(question).toMatch(/could not be saved: the disk is full\. If you go on without saving, this work is offered to you/);
    expect(vi.mocked(confirmInApp).mock.calls[0]![1]).toMatchObject({ yes: 'Close without saving', no: 'Keep open' });
    expect(said).toEqual([{ turn: 2, said: 'asking' }, { turn: 2, said: 'stay' }]);
    expect(s().leaving).toBeNull();
    expect(s().dirty).toBe(true);
  });

  it('goes without saving when told to, and leaves the copy for recovery', async () => {
    vi.spyOn(ipc, 'saveProject').mockRejectedValue('the disk is full');
    answers = true;
    s().addPage('Drawn');
    await answerLeaving({ turn: 2, why: 'quit' });
    expect(said.at(-1)).toEqual({ turn: 2, said: 'go' });
    expect(kept.get(slotKey)).toContain('Drawn');
  });

  it('keeps what was typed about the project with the drawing, and both come back', async () => {
    vi.spyOn(ipc, 'saveProject').mockRejectedValue('the disk is full');
    answers = true;
    s().updateMeta({ name: 'Harbour Annex, phase 2', customer: 'Example Customer' });
    await answerLeaving({ turn: 2, why: 'close' });
    expect(question).toMatch(/this work is offered to you/);
    // The next start: the project as it was last saved, and the offer.
    useStore.setState({ meta, doc: emptyDocument(), dirty: false, recovery: { savedAt: 2 } });
    s().restoreRecovery();
    expect(s().meta).toMatchObject({ id: 'p-go', name: 'Harbour Annex, phase 2', customer: 'Example Customer', updatedAt: 1 });
    expect(s().dirty).toBe(true);
  });

  it('writes the copy for recovery again where only the details changed since', async () => {
    vi.spyOn(ipc, 'saveProject').mockRejectedValue('the disk is full');
    answers = false;
    s().addPage('Drawn');
    await answerLeaving({ turn: 2, why: 'close' });
    s().updateMeta({ ticket: 'CHG-EXAMPLE' });
    await answerLeaving({ turn: 3, why: 'close' });
    expect(kept.get(slotKey)).toContain('CHG-EXAMPLE');
  });

  it('a copy from before the details were kept restores the drawing and leaves them', () => {
    kept.set(slotKey, JSON.stringify({ savedAt: 5, document: { ...emptyDocument(), pages: [{ ...emptyDocument().pages[0]!, name: 'Older' }] } }));
    useStore.setState({ recovery: { savedAt: 5 } });
    s().restoreRecovery();
    expect(s().doc.pages.map((p) => p.name)).toEqual(['Older']);
    expect(s().meta).toEqual(meta);
  });

  it('is not waited for longer than its limit', async () => {
    vi.spyOn(ipc, 'saveProject').mockImplementation(() => untilTheEnd(null));
    s().addPage('Drawn');
    void answerLeaving({ turn: 3, why: 'close' });
    await vi.advanceTimersByTimeAsync(SAVE_LIMIT_MS - 100);
    expect(question).toBeNull();
    await vi.advanceTimersByTimeAsync(200);
    expect(question).toMatch(/had not ended after 5 seconds/);
    expect(said).toEqual([{ turn: 3, said: 'asking' }]);
    // The close button pressed again under the question: the same question.
    await answerLeaving({ turn: 4, why: 'close' });
    expect(said.at(-1)).toEqual({ turn: 4, said: 'asking' });
    expect(confirmInApp).toHaveBeenCalledTimes(1);
  });

  it('goes by itself once the save has gone through under the question', async () => {
    const real = await vi.importActual<typeof import('../lib/ask')>('../lib/ask');
    vi.mocked(confirmInApp).mockImplementation(real.confirmInApp);
    let written: () => void = () => undefined;
    vi.spyOn(ipc, 'saveProject').mockImplementation(() => new Promise((r) => { written = () => r(null); }));
    s().addPage('Drawn');
    const going = answerLeaving({ turn: 3, why: 'close' });
    await vi.advanceTimersByTimeAsync(SAVE_LIMIT_MS + 100);
    expect(said).toEqual([{ turn: 3, said: 'asking' }]);
    // What held the database lets it go.
    written();
    await vi.advanceTimersByTimeAsync(2000);
    expect(s().dirty).toBe(false);
    expect(said.at(-1), 'the question was left standing over a saved project').toEqual({ turn: 3, said: 'go' });
    await going;
  });

  it('is said in the status line only until it is saved', async () => {
    vi.spyOn(ipc, 'saveProject').mockRejectedValueOnce('the database is locked').mockResolvedValue(null);
    answers = false;
    s().addPage('Drawn');
    await answerLeaving({ turn: 1, why: 'close' });
    expect(s().statusMessage).toMatch(/could not be saved \(the database is locked\)/);
    await s().saveProject();
    expect(s().statusMessage).toBeNull();
  });

  it('asks where another window saved the project since', async () => {
    vi.spyOn(ipc, 'saveProject').mockResolvedValue(1234);
    answers = false;
    s().addPage('Drawn');
    await answerLeaving({ turn: 1, why: 'close' });
    expect(question).toMatch(/saved from another window/);
    expect(said.at(-1)?.said).toBe('stay');
  });
});

describe('a project that is kept in a shared folder', () => {
  beforeEach(() => useStore.setState((x) => ({ settings: { ...x.settings, projectFolder: '/shared/annex' } })));
  afterEach(() => useStore.setState((x) => ({ settings: { ...x.settings, projectFolder: null } })));

  it('is let go of, so nobody is told for minutes that it is open here', async () => {
    vi.spyOn(ipc, 'keepProject').mockResolvedValue({ folder: '/shared/annex', lock: null });
    s().addPage('Drawn');
    await answerLeaving({ turn: 1, why: 'close' });
    expect(ipc.keepProject).toHaveBeenCalledTimes(1);
    expect(ipc.releaseProjectLock).toHaveBeenCalledWith('p-go');
  });

  it('whose folder does not answer is safe on this computer: the window goes after the limit, unasked', async () => {
    vi.spyOn(ipc, 'keepProject').mockImplementation(() => untilTheEnd({ folder: '/shared/annex', lock: null }));
    s().addPage('Drawn');
    void answerLeaving({ turn: 1, why: 'close' });
    await vi.advanceTimersByTimeAsync(SAVE_LIMIT_MS + 1500);
    expect(question).toBeNull();
    expect(said).toEqual([{ turn: 1, said: 'go' }]);
    expect(written()).toHaveLength(1);
  });
});

describe('view only', () => {
  it('saves nothing and goes at once', async () => {
    useStore.setState({ viewOnly: true });
    await answerLeaving({ turn: 1, why: 'close' });
    expect(ipc.saveProject).not.toHaveBeenCalled();
    expect(said).toEqual([{ turn: 1, said: 'go' }]);
  });

  it('with work it could not save when the licence ended, keeps it for recovery and goes', async () => {
    s().addPage('Drawn before');
    useStore.setState({ viewOnly: true });
    await answerLeaving({ turn: 1, why: 'close' });
    expect(ipc.saveProject).not.toHaveBeenCalled();
    expect(kept.get(slotKey)).toContain('Drawn before');
    expect(said).toEqual([{ turn: 1, said: 'go' }]);
  });
});

describe('a project closed by hand whose save fails', () => {
  it('asks, and stays open unless told to go without saving', async () => {
    vi.spyOn(ipc, 'saveProject').mockRejectedValue('the disk is full');
    s().addPage('Drawn');
    answers = false;
    await s().closeProject();
    expect(question).toMatch(/could not be saved: the disk is full/);
    expect(s().meta?.id).toBe('p-go');
    expect(s().statusMessage).toMatch(/^Not closed/);
    answers = true;
    await s().closeProject();
    expect(s().meta).toBeNull();
    expect(kept.get(slotKey), 'the work is offered at the next opening').toContain('Drawn');
  });

  it('is not left for another project over its unsaved work', async () => {
    vi.spyOn(ipc, 'saveProject').mockRejectedValue('the disk is full');
    const load = vi.spyOn(ipc, 'loadProject').mockResolvedValue({ meta: { ...meta, id: 'p-next' }, documentVersion: 1, document: emptyDocument() as never });
    answers = false;
    s().addPage('Drawn');
    await s().openProject('p-next');
    expect(load).not.toHaveBeenCalled();
    expect(s().meta?.id).toBe('p-go');
    expect(s().doc.pages.map((p) => p.name)).toContain('Drawn');
  });
});
