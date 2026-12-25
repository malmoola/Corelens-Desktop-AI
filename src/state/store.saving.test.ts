/**
 * A save takes time, and work goes on while it does.
 *
 * The write to disk, and for a project kept in a company folder the write
 * to the share, are waited for. Whatever is drawn or typed in that time is
 * not in what was written: it must still count as unsaved when the save
 * comes back, and a save that comes back after its project was closed, or
 * another opened, must not touch what is open now.
 */
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { ipc } from '../lib/ipc';
import { createErrorReporter, setErrorReporter } from '../lib/unhandled';
import { autosaveFailureSaid, useStore } from './store';

const meta = { id: 'p-save', name: 'Site A', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };

/** A write that finishes when the test says so. */
function heldWrite() {
  let finish: () => void = () => undefined;
  const written: unknown[] = [];
  vi.spyOn(ipc, 'saveProject').mockImplementation((payload) => {
    written.push(payload);
    // Saved: nothing to say about what was there.
    return new Promise<number | null>((resolve) => {
      finish = () => resolve(null);
    });
  });
  vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
  vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
  return { finish: () => finish(), written };
}

afterEach(() => {
  vi.restoreAllMocks();
  useStore.setState({ meta: null, dirty: false });
});

describe('unsaved work on offer after a crash', () => {
  const slotKey = 'corelens.recovery.p-save';
  // The tests run without a browser; the slot is kept in the browser's
  // storage, so one is stood in for it here.
  const kept = new Map<string, string>();
  const standIn = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) };
  const had = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  beforeAll(() => Object.defineProperty(globalThis, 'localStorage', { value: standIn, configurable: true }));
  afterAll(() => {
    if (had) Object.defineProperty(globalThis, 'localStorage', had);
    else delete (globalThis as { localStorage?: unknown }).localStorage;
  });
  const offer = () => {
    const doc = useStore.getState().doc;
    const recovered = { ...doc, pages: doc.pages.map((p, n) => (n === 0 ? { ...p, name: 'What was being drawn' } : p)) };
    localStorage.setItem(slotKey, JSON.stringify({ savedAt: 50, document: recovered }));
    useStore.setState({ meta, dirty: false, recovery: { savedAt: 50 } });
  };

  it('is still there to be restored after a save made before it was answered', async () => {
    vi.spyOn(ipc, 'saveProject').mockResolvedValue(null);
    vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
    vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
    offer();
    // Something small done while the offer stands, and autosave follows.
    useStore.getState().addPage('Looked around first');
    await useStore.getState().saveProject({ auto: true });
    expect(localStorage.getItem(slotKey), 'the save threw the offered work away').not.toBeNull();

    useStore.getState().restoreRecovery();
    expect(useStore.getState().doc.pages[0]?.name).toBe('What was being drawn');
    expect(useStore.getState().recovery).toBeNull();
    expect(localStorage.getItem(slotKey), 'answered, the slot is done with').toBeNull();
  });

  it('says so when there is nothing left to restore', () => {
    offer();
    localStorage.removeItem(slotKey);
    useStore.setState({ statusMessage: null });
    useStore.getState().restoreRecovery();
    expect(useStore.getState().recovery).toBeNull();
    expect(useStore.getState().statusMessage ?? '', 'Restore did nothing and said nothing').toMatch(/could not be found|nothing was restored/i);
  });
});

describe('a save that is still being written', () => {
  it('leaves an edit made meanwhile unsaved', async () => {
    const write = heldWrite();
    useStore.setState({ meta, dirty: true });
    const pagesBefore = useStore.getState().doc.pages.length;

    const saving = useStore.getState().saveProject({ auto: true });
    // Drawn while the write is away.
    useStore.getState().addPage('Drawn during the save');
    expect(useStore.getState().doc.pages.length).toBe(pagesBefore + 1);
    write.finish();
    await saving;

    const after = useStore.getState();
    expect((write.written[0] as { document: { pages: unknown[] } }).document.pages.length, 'what was written is what there was when the save began').toBe(pagesBefore);
    expect(after.dirty, 'the page added during the save is not on disk').toBe(true);
    expect(after.doc.pages.length).toBe(pagesBefore + 1);
  });

  it('keeps a project detail typed meanwhile, and still counts it unsaved', async () => {
    const write = heldWrite();
    useStore.setState({ meta, dirty: true });

    const saving = useStore.getState().saveProject({ auto: true });
    useStore.getState().updateMeta({ site: 'Building 2' });
    write.finish();
    await saving;

    const after = useStore.getState();
    expect(after.meta?.site, 'the detail typed during the save was put back').toBe('Building 2');
    expect(after.dirty).toBe(true);
    expect(after.meta?.updatedAt, 'the time of the save is still recorded').toBeGreaterThan(1);
  });

  it('marks the project saved when nothing changed meanwhile', async () => {
    const write = heldWrite();
    useStore.setState({ meta, dirty: true });
    const saving = useStore.getState().saveProject();
    write.finish();
    await saving;
    expect(useStore.getState().dirty).toBe(false);
    expect(useStore.getState().lastSavedAt).toBe(useStore.getState().meta?.updatedAt);
  });

  it('touches nothing when another project is open by the time it comes back', async () => {
    const write = heldWrite();
    useStore.setState({ meta, dirty: true });
    const saving = useStore.getState().saveProject({ auto: true });
    // Another project opened while the first one's write is away.
    const other = { ...meta, id: 'p-other', name: 'Site B', updatedAt: 7 };
    useStore.setState({ meta: other, dirty: true });
    write.finish();
    await saving;

    const after = useStore.getState();
    expect(after.meta?.id, 'the old project was put back over the open one').toBe('p-other');
    expect(after.meta?.updatedAt).toBe(7);
    expect(after.dirty, 'the open project was marked saved by another project\'s save').toBe(true);
  });

  it('touches nothing when the project was closed by the time it comes back', async () => {
    const write = heldWrite();
    useStore.setState({ meta, dirty: true });
    const saving = useStore.getState().saveProject({ auto: true });
    useStore.setState({ meta: null, dirty: false });
    write.finish();
    await saving;
    expect(useStore.getState().meta, 'a closed project came back').toBeNull();
  });
});

describe('an autosave that could not be written', () => {
  // The autosave is armed by a save coming back or by the first unsaved
  // edit. One that failed left neither, so nothing was saved again until
  // somebody pressed for it: the store tries again itself.
  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
    vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
    useStore.setState({ meta, dirty: true, statusMessage: null, saveConflict: null, viewOnly: false });
  });
  afterEach(async () => {
    // Whatever is still waiting to be tried belongs to this test.
    useStore.setState({ dirty: false });
    await vi.advanceTimersByTimeAsync(60_000);
    vi.useRealTimers();
  });

  it('is tried again after a pause, and says why it was not saved', async () => {
    const save = vi.spyOn(ipc, 'saveProject').mockRejectedValueOnce(new Error('disk I/O error')).mockResolvedValue(null);
    const failed = await useStore.getState().saveProject({ auto: true }).catch((err: unknown) => err);
    expect(failed).toMatchObject({ message: 'disk I/O error' });
    expect(useStore.getState().statusMessage ?? '').toContain('disk I/O error');
    expect(useStore.getState().dirty).toBe(true);
    // Whoever started it can tell this failure, already said, from any other.
    expect(autosaveFailureSaid(failed)).toBe(true);
    expect(autosaveFailureSaid(new Error('disk I/O error'))).toBe(false);
    // More is drawn; nothing about it arms a save.
    useStore.getState().addPage('Drawn after the failure');
    await vi.advanceTimersByTimeAsync(9_000);
    expect(save).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(2_000);
    expect(save, 'nothing was saved again after the one that failed').toHaveBeenCalledTimes(2);
    expect((save.mock.calls[1]![0].document as { pages: { name: string }[] }).pages.map((p) => p.name)).toContain('Drawn after the failure');
    expect(useStore.getState().dirty).toBe(false);
    expect(autosaveFailureSaid(failed)).toBe(false);
    expect(useStore.getState().statusMessage, 'the line said it was not saved after it was').toBeNull();
    // And once saved, it is not tried any more.
    await vi.advanceTimersByTimeAsync(60_000);
    expect(save).toHaveBeenCalledTimes(2);
  });

  it('keeps being tried while it keeps failing, without a rejection nobody hears', async () => {
    const unheard: unknown[] = [];
    const hear = (reason: unknown) => void unheard.push(reason);
    process.on('unhandledRejection', hear);
    const save = vi.spyOn(ipc, 'saveProject').mockRejectedValue(new Error('disk I/O error'));
    await expect(useStore.getState().saveProject({ auto: true })).rejects.toThrow();
    await vi.advanceTimersByTimeAsync(31_000);
    expect(save.mock.calls.length).toBeGreaterThanOrEqual(4);
    expect(useStore.getState().dirty).toBe(true);
    save.mockResolvedValue(null);
    await vi.advanceTimersByTimeAsync(11_000);
    expect(useStore.getState().dirty).toBe(false);
    process.off('unhandledRejection', hear);
    expect(unheard).toEqual([]);
  });

  it('puts the reason in the app\u2019s log once, not at every try', async () => {
    const logged: string[] = [];
    setErrorReporter(createErrorReporter((r) => logged.push(`${r.where}: ${r.message}`)));
    vi.spyOn(ipc, 'saveProject').mockRejectedValue('Local database error: database is locked');
    await expect(useStore.getState().saveProject({ auto: true })).rejects.toBeDefined();
    await vi.advanceTimersByTimeAsync(31_000);
    setErrorReporter(null);
    expect(logged).toEqual(['autosave: Local database error: database is locked']);
  });

  it('and why the shared folder could not be written, once while it cannot, without the folder', async () => {
    const logged: string[] = [];
    setErrorReporter(createErrorReporter((r) => logged.push(`${r.where}: ${r.message}`)));
    vi.spyOn(ipc, 'saveProject').mockResolvedValue(null);
    vi.spyOn(ipc, 'keepProject').mockRejectedValue('Could not write /shared/example-site/project.corelens: Permission denied');
    useStore.setState((s) => ({ settings: { ...s.settings, projectFolder: '/shared/example-site' } }));
    await useStore.getState().saveProject();
    useStore.getState().addPage('Drawn since');
    await useStore.getState().saveProject();
    setErrorReporter(null);
    useStore.setState((s) => ({ settings: { ...s.settings, projectFolder: null } }));
    expect(logged).toEqual(['shared folder: Could not write <folder>: Permission denied']);
  });

  it('is not tried again once a save asked for by hand has gone through', async () => {
    const save = vi.spyOn(ipc, 'saveProject').mockRejectedValueOnce(new Error('disk I/O error')).mockResolvedValue(null);
    await expect(useStore.getState().saveProject({ auto: true })).rejects.toThrow();
    await useStore.getState().saveProject();
    expect(save).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(save).toHaveBeenCalledTimes(2);
  });

  it('is not tried for a project that has been left, nor into another', async () => {
    const save = vi.spyOn(ipc, 'saveProject').mockRejectedValueOnce(new Error('disk I/O error')).mockResolvedValue(null);
    await expect(useStore.getState().saveProject({ auto: true })).rejects.toThrow();
    useStore.setState({ meta: { ...meta, id: 'p-other', name: 'Site B' }, dirty: true });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(save, "another project was saved by the first one's second try").toHaveBeenCalledTimes(1);
  });

  it('a save asked for by hand that fails is left to whoever asked', async () => {
    const save = vi.spyOn(ipc, 'saveProject').mockRejectedValue(new Error('disk I/O error'));
    await expect(useStore.getState().saveProject()).rejects.toThrow('disk I/O error');
    await vi.advanceTimersByTimeAsync(60_000);
    expect(save).toHaveBeenCalledTimes(1);
  });
});

describe('the project list after a save', () => {
  const other = { ...meta, id: 'p-other', name: 'Site B', updatedAt: 5 };
  const lists = () => {
    vi.spyOn(ipc, 'saveProject').mockResolvedValue(null);
    vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
    return vi.spyOn(ipc, 'listProjects').mockResolvedValue([other, meta]);
  };

  it('an autosave changes only the saved project\'s entry, at the top with its new time', async () => {
    const listed = lists();
    useStore.setState({ meta: { ...meta, site: 'Building 2' }, dirty: true, projects: [other, meta] });
    await useStore.getState().saveProject({ auto: true });
    const after = useStore.getState();
    expect(listed, 'every project was listed again for one autosave').not.toHaveBeenCalled();
    expect(after.projects.map((p) => p.id)).toEqual(['p-save', 'p-other']);
    expect(after.projects[0]?.updatedAt).toBe(after.meta?.updatedAt);
    expect(after.projects[0]?.site, 'the card shows what was written').toBe('Building 2');
    expect(after.projects[1]).toBe(other);
  });

  it('a save by hand, a renamed project and one not listed yet still list everything', async () => {
    const listed = lists();
    useStore.setState({ meta, dirty: true, projects: [other, meta] });
    await useStore.getState().saveProject();
    expect(listed).toHaveBeenCalledTimes(1);

    useStore.setState({ meta: { ...meta, name: 'Site A, renamed' }, dirty: true, projects: [other, meta] });
    await useStore.getState().saveProject({ auto: true });
    expect(listed).toHaveBeenCalledTimes(2);

    useStore.setState({ meta, dirty: true, projects: [other] });
    await useStore.getState().saveProject({ auto: true });
    expect(listed).toHaveBeenCalledTimes(3);
  });
});
