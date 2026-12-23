/**
 * Two copies of one project, and neither written over the other in silence.
 *
 * A project kept in a company folder has a copy on each engineer's
 * computer and one in the folder; a project open in two windows has one in
 * each. Whichever was written last used to win without a word: a copy
 * nobody had touched since last week opened in place of a colleague's work
 * and replaced it at the next save, and a window left open took another
 * window's hour of work with one autosave.
 */
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';

import { ipc, type KeptStatus, type Placed, type ProjectPackage } from '../lib/ipc';
import { useStore } from './store';

const meta = (updatedAt: number, name = 'Core upgrade') =>
  ({ id: 'p-kept', name, customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt, archived: false });
const doc = (pageName: string) => ({ ...useStore.getState().doc, pages: useStore.getState().doc.pages.map((p, n) => (n === 0 ? { ...p, name: pageName } : p)) });
const pkg = (updatedAt: number, pageName: string): ProjectPackage => ({ meta: meta(updatedAt), documentVersion: 1, document: doc(pageName) as never });
const status = (over: Partial<KeptStatus>): KeptStatus => ({ folder: '/shared/core-upgrade', exists: true, updatedAt: 800, seenAt: 500, lock: null, ...over });

/** Everything a project being opened asks of the backend, answered. */
function backend(opts: { local: ProjectPackage; shared?: ProjectPackage; status?: KeptStatus | null; folder?: string | null; placed?: Partial<Placed> }) {
  const saved: { pkg: ProjectPackage; known: number | null | undefined }[] = [];
  const kept: { json: string; known: number | null }[] = [];
  const seen: number[] = [];
  vi.spyOn(ipc, 'loadProject').mockImplementation(async (id) => (id === opts.local.meta.id ? opts.local : null));
  vi.spyOn(ipc, 'saveProject').mockImplementation(async (p, known) => {
    saved.push({ pkg: p, known });
    return null;
  });
  vi.spyOn(ipc, 'getSettings').mockResolvedValue((opts.folder === null ? {} : { projectFolder: opts.folder ?? '/shared/core-upgrade', sharedProjectsFolder: '/shared' }) as never);
  vi.spyOn(ipc, 'keptProjectStatus').mockResolvedValue(opts.status === undefined ? status({}) : opts.status);
  vi.spyOn(ipc, 'readKeptProject').mockResolvedValue({
    text: JSON.stringify(opts.shared ?? pkg(800, 'From the folder')),
    placed: { workspaceId: 'ws-example', made: false, madeLocalOnly: false, keptAssistantsOut: false, ...opts.placed },
  });
  vi.spyOn(ipc, 'keepProject').mockImplementation(async (_id, json, _yaml, known) => {
    kept.push({ json, known });
    return { folder: '/shared/core-upgrade', overwrote: null, lock: null };
  });
  vi.spyOn(ipc, 'noteKeptSeen').mockImplementation(async (_id, at) => void seen.push(at));
  vi.spyOn(ipc, 'keepProjectLock').mockResolvedValue(null);
  vi.spyOn(ipc, 'releaseProjectLock').mockResolvedValue();
  vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
  vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
  vi.spyOn(ipc, 'linkProjectFolder').mockResolvedValue('/shared/core-upgrade');
  return { saved, kept, seen };
}
const page = () => useStore.getState().doc.pages[0]?.name;

// The tests run without a browser. A project being opened listens for the
// window closing and keeps its crash copy in the browser's storage, so a
// window and a storage are stood in for them here.
const kept = new Map<string, string>();
const stoodIn = {
  window: { addEventListener: () => undefined, removeEventListener: () => undefined },
  localStorage: { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) },
};
const had = Object.fromEntries(Object.keys(stoodIn).map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]));
beforeAll(() => {
  for (const [k, value] of Object.entries(stoodIn)) Object.defineProperty(globalThis, k, { value, configurable: true });
});
afterAll(() => {
  for (const k of Object.keys(stoodIn)) {
    if (had[k]) Object.defineProperty(globalThis, k, had[k]!);
    else delete (globalThis as Record<string, unknown>)[k];
  }
});
/** Lets what is waiting on the backend go on. */
const settle = async () => {
  for (let n = 0; n < 20; n += 1) await Promise.resolve();
  await new Promise((r) => setTimeout(r, 0));
};

afterEach(async () => {
  useStore.setState({ dirty: false, saveConflict: null });
  useStore.getState().answerCopyQuestion('local');
  await useStore.getState().closeProject();
  vi.restoreAllMocks();
});

describe('a kept project changed here and in the folder since the two last matched', () => {
  it('is asked about, and nothing is opened or written until it is answered', async () => {
    const b = backend({ local: pkg(900, 'Drawn here') });
    const opening = useStore.getState().openProject('p-kept');
    await settle();
    const q = useStore.getState().copyQuestion;
    expect(q, 'one of the two was picked without asking').not.toBeNull();
    expect(q).toMatchObject({ name: 'Core upgrade', localAt: 900, sharedAt: 800 });
    expect(useStore.getState().meta, 'a copy was opened before the answer').toBeNull();
    expect(b.saved).toEqual([]);
    expect(b.kept).toEqual([]);
    useStore.getState().answerCopyQuestion('local');
    await opening;
  });

  it('opens the shared copy when that is the answer, and keeps this computer\'s as a project of its own', async () => {
    const b = backend({ local: pkg(900, 'Drawn here') });
    const opening = useStore.getState().openProject('p-kept');
    await settle();
    useStore.getState().answerCopyQuestion('shared');
    await opening;
    expect(page()).toBe('From the folder');
    expect(useStore.getState().copyQuestion).toBeNull();
    // This computer's copy, under an id and a name of its own, first.
    const aside = b.saved.find((s) => s.pkg.meta.id !== 'p-kept');
    expect(aside, "this computer's copy was thrown away").toBeDefined();
    expect((aside!.pkg.document as { pages: { name: string }[] }).pages[0]!.name).toBe('Drawn here');
    expect(aside!.pkg.meta.name).toMatch(/^Core upgrade \(this computer's copy, /);
    // Then the shared copy as this project's, and noted as read.
    expect(b.saved.some((s) => s.pkg.meta.id === 'p-kept' && s.pkg.meta.updatedAt === 800)).toBe(true);
    expect(b.seen).toEqual([800]);
    expect(b.kept, 'the folder was written to').toEqual([]);
  });

  it('opens this computer\'s copy when that is the answer, keeps the shared one as a project of its own, and writes the folder', async () => {
    const b = backend({ local: pkg(900, 'Drawn here') });
    const opening = useStore.getState().openProject('p-kept');
    await settle();
    useStore.getState().answerCopyQuestion('local');
    await opening;
    await settle();
    expect(page()).toBe('Drawn here');
    const aside = b.saved.find((s) => s.pkg.meta.id !== 'p-kept');
    expect(aside, "the colleague's copy was thrown away").toBeDefined();
    expect((aside!.pkg.document as { pages: { name: string }[] }).pages[0]!.name).toBe('From the folder');
    expect(aside!.pkg.meta.name).toMatch(/^Core upgrade \(shared copy, /);
    // The folder now holds what was chosen, written knowing what it replaced.
    expect(b.kept.length, 'the folder still holds the other copy').toBe(1);
    expect(b.kept[0]!.known).toBe(800);
    expect(JSON.parse(b.kept[0]!.json).document.pages[0].name).toBe('Drawn here');
  });

  it('says so when the newer shared copy made the project\'s workspace stricter on the way in', async () => {
    useStore.setState({ workspaceTree: { workspaces: [{ id: 'ws-example', name: 'Example Customer', unassigned: false, createdMs: 1 }], placement: { 'p-kept': 'ws-example' } } as never });
    backend({ local: pkg(500, 'As it was'), status: status({ updatedAt: 800, seenAt: 500 }), placed: { madeLocalOnly: true, keptAssistantsOut: true } });
    await useStore.getState().openProject('p-kept');
    expect(page()).toBe('From the folder');
    const said = useStore.getState().statusMessage ?? '';
    expect(said).toContain('Example Customer is now local only');
    expect(said).toContain('now kept out of Example Customer');
  });

  it('is not asked when only the folder moved on: that copy opens, and is noted as read', async () => {
    const b = backend({ local: pkg(500, 'As it was'), status: status({ updatedAt: 800, seenAt: 500 }) });
    await useStore.getState().openProject('p-kept');
    expect(useStore.getState().copyQuestion).toBeNull();
    expect(page()).toBe('From the folder');
    expect(b.seen).toEqual([800]);
    expect(b.saved.every((s) => s.pkg.meta.id === 'p-kept'), 'a copy was set aside with nothing to set aside').toBe(true);
  });

  it('is not asked when only this computer\'s moved on', async () => {
    backend({ local: pkg(900, 'Drawn here'), status: status({ updatedAt: 500, seenAt: 500 }) });
    await useStore.getState().openProject('p-kept');
    expect(useStore.getState().copyQuestion).toBeNull();
    expect(page()).toBe('Drawn here');
  });
});

describe('keeping a project in a folder that already holds a different copy of it', () => {
  it('asks, and does not write over that copy unasked', async () => {
    const b = backend({ local: pkg(900, 'Drawn here'), folder: null, status: null });
    await useStore.getState().openProject('p-kept');
    // Kept before, let go, worked on by a colleague in the folder since.
    vi.spyOn(ipc, 'keptProjectStatus').mockResolvedValue(status({ updatedAt: 800, seenAt: null }));
    useStore.setState((st) => ({ settings: { ...st.settings, sharedProjectsFolder: '/shared' } }));
    const keeping = useStore.getState().keepInSharedFolder();
    await settle();
    expect(useStore.getState().copyQuestion, 'the copy in the folder was replaced without asking').not.toBeNull();
    expect(b.kept).toEqual([]);
    useStore.getState().answerCopyQuestion('local');
    await keeping;
    await settle();
    expect(b.kept.length).toBe(1);
    expect(b.saved.some((s) => s.pkg.meta.id !== 'p-kept' && /shared copy/.test(s.pkg.meta.name)), "the colleague's copy was not kept").toBe(true);
  });

  it('lets no save reach the folder until the question is answered', async () => {
    // A save can come at any moment: the autosave armed by the last edit,
    // or Ctrl+S, which is heard under the question. Sent to the folder
    // before the answer it replaced the copy there with nothing to compare
    // against, and "Use the shared copy" then opened this window's own work.
    const b = backend({ local: pkg(900, 'Drawn here'), folder: null, status: null });
    await useStore.getState().openProject('p-kept');
    let tell: (s: KeptStatus) => void = () => undefined;
    vi.spyOn(ipc, 'keptProjectStatus').mockImplementation(() => new Promise((resolve) => { tell = resolve; }));
    const keeping = useStore.getState().keepInSharedFolder();
    await settle();
    // The folder is the project's from here, and has not been read yet.
    useStore.getState().addPage('Drawn meanwhile');
    await useStore.getState().saveProject({ auto: true });
    expect(b.kept, 'a save wrote the folder before it had been read').toEqual([]);
    tell(status({ updatedAt: 800, seenAt: null }));
    await settle();
    expect(useStore.getState().copyQuestion).not.toBeNull();
    useStore.getState().addPage('And under the question');
    await useStore.getState().saveProject();
    expect(b.kept, 'a save wrote over the copy in the folder while the question was open').toEqual([]);
    // What opens next is whatever is stored as this project by then.
    vi.spyOn(ipc, 'loadProject').mockImplementation(async () => b.saved.filter((x) => x.pkg.meta.id === 'p-kept').at(-1)!.pkg);
    useStore.getState().answerCopyQuestion('shared');
    await keeping;
    await settle();
    expect(page(), "the colleague's copy is not what opened").toBe('From the folder');
    expect(b.kept).toEqual([]);
    const aside = b.saved.find((x) => x.pkg.meta.id !== 'p-kept');
    expect((aside!.pkg.document as { pages: { name: string }[] }).pages.map((x) => x.name)).toContain('And under the question');
  });

  it('just writes it when the folder holds nothing, or the same copy', async () => {
    const b = backend({ local: pkg(900, 'Drawn here'), folder: null, status: null });
    await useStore.getState().openProject('p-kept');
    vi.spyOn(ipc, 'keptProjectStatus').mockResolvedValue(status({ exists: false, updatedAt: null, seenAt: null }));
    await useStore.getState().keepInSharedFolder();
    expect(useStore.getState().copyQuestion).toBeNull();
    expect(b.kept.length).toBe(1);
  });
});

describe('two saves of a kept project, the second begun while the first is still writing the folder', () => {
  /** Folder writes that finish when the test says so, and what was under way. */
  const heldFolder = () => {
    const sent: { known: number | null; finish: () => void }[] = [];
    const log: string[] = [];
    let now = 0;
    let most = 0;
    vi.spyOn(ipc, 'keepProject').mockImplementation((_id, _json, _yaml, known) => new Promise((resolve) => {
      now += 1;
      most = Math.max(most, now);
      log.push('folder write begun');
      sent.push({ known, finish: () => { now -= 1; log.push('folder write done'); resolve({ folder: '/shared/core-upgrade', overwrote: null, lock: null }); } });
    }));
    vi.spyOn(ipc, 'releaseProjectLock').mockImplementation(async () => void log.push('lock let go'));
    return { sent, log, most: () => most };
  };
  const openKept = async () => {
    const b = backend({ local: pkg(900, 'Drawn here'), status: status({ updatedAt: 900, seenAt: 900 }) });
    await useStore.getState().openProject('p-kept');
    return b;
  };

  it('write the folder one after the other, the second knowing what the first wrote', async () => {
    const b = await openKept();
    const folder = heldFolder();
    useStore.getState().addPage('More');
    const first = useStore.getState().saveProject({ auto: true });
    await settle();
    useStore.getState().addPage('And more');
    const second = useStore.getState().saveProject();
    await settle();
    expect(folder.most(), 'two writes of the shared copy were under way together').toBe(1);
    expect(folder.sent.map((x) => x.known)).toEqual([900]);
    folder.sent[0]!.finish();
    await settle();
    const mine = b.saved.filter((x) => x.pkg.meta.id === 'p-kept' && x.known !== undefined);
    expect(folder.sent.length).toBe(2);
    expect(folder.sent[1]!.known, 'the second was sent with the stamp from before the first, and would be told it replaced a colleague').toBe(mine.at(-2)!.pkg.meta.updatedAt);
    folder.sent[1]!.finish();
    await Promise.all([first, second]);
    expect(folder.most()).toBe(1);
  });

  it('closing waits for both before this computer\'s lock is let go', async () => {
    await openKept();
    const folder = heldFolder();
    useStore.getState().addPage('More');
    const first = useStore.getState().saveProject({ auto: true });
    await settle();
    // Still unsaved until the first save is back, so closing saves again.
    const closing = useStore.getState().closeProject();
    await settle();
    expect(folder.log).toEqual(['folder write begun']);
    folder.sent[0]!.finish();
    await settle();
    expect(folder.log).toEqual(['folder write begun', 'folder write done', 'folder write begun']);
    folder.sent[1]!.finish();
    await Promise.all([first, closing]);
    expect(folder.log).toEqual(['folder write begun', 'folder write done', 'folder write begun', 'folder write done', 'lock let go']);
  });
});

describe('unsaved work kept after a crash, where a colleague has saved to the folder since', () => {
  const slotKey = 'corelens.recovery.p-kept';
  const crashed = (savedAt: number) => kept.set(slotKey, JSON.stringify({ savedAt, document: doc('Unsaved before the crash') }));
  const pageOf = (x: { pkg: ProjectPackage }) => (x.pkg.document as { pages: { name: string }[] }).pages[0]!.name;
  afterEach(() => {
    kept.clear();
    useStore.setState({ recovery: null });
  });

  it('is kept as a project of its own when the shared copy opens: not deleted unseen, not offered over the colleague\'s work', async () => {
    // Saved here at 500, the window died with work from 700, the colleague saved at 800.
    const b = backend({ local: pkg(500, 'Saved here'), status: status({ updatedAt: 800, seenAt: 500 }) });
    crashed(700);
    await useStore.getState().openProject('p-kept');
    expect(page()).toBe('From the folder');
    const aside = b.saved.find((x) => x.pkg.meta.id !== 'p-kept');
    expect(aside, 'the only copy of the unsaved work was deleted').toBeDefined();
    expect(pageOf(aside!)).toBe('Unsaved before the crash');
    expect(aside!.pkg.meta.name).toMatch(/^Core upgrade \(unsaved work, /);
    expect(useStore.getState().statusMessage ?? '').toContain(aside!.pkg.meta.name);
    // Restoring it here would put work based on the old copy over the colleague's.
    expect(useStore.getState().recovery).toBeNull();
    expect(kept.has(slotKey)).toBe(false);
  });

  it('is kept too when the shared copy was chosen at the question, beside this computer\'s saved copy', async () => {
    const b = backend({ local: pkg(900, 'Saved here') });
    crashed(950);
    const opening = useStore.getState().openProject('p-kept');
    await settle();
    useStore.getState().answerCopyQuestion('shared');
    await opening;
    expect(page()).toBe('From the folder');
    const asides = b.saved.filter((x) => x.pkg.meta.id !== 'p-kept');
    expect(asides.map(pageOf).sort()).toEqual(['Saved here', 'Unsaved before the crash']);
    expect(useStore.getState().recovery).toBeNull();
    expect(kept.has(slotKey)).toBe(false);
  });

  it('is offered if it could not be kept aside, since it is the only copy', async () => {
    const b = backend({ local: pkg(500, 'Saved here'), status: status({ updatedAt: 800, seenAt: 500 }) });
    vi.spyOn(ipc, 'saveProject').mockImplementation(async (p, known) => {
      if (p.meta.id !== 'p-kept') throw new Error('database is locked');
      b.saved.push({ pkg: p, known });
      return null;
    });
    crashed(700);
    await useStore.getState().openProject('p-kept');
    expect(page()).toBe('From the folder');
    expect(useStore.getState().recovery).toEqual({ savedAt: 700 });
    expect(kept.has(slotKey)).toBe(true);
  });

  it('older than this computer\'s own last save is stale, and goes as before', async () => {
    const b = backend({ local: pkg(500, 'Saved here'), status: status({ updatedAt: 800, seenAt: 500 }) });
    crashed(400);
    await useStore.getState().openProject('p-kept');
    expect(b.saved.every((x) => x.pkg.meta.id === 'p-kept')).toBe(true);
    expect(useStore.getState().recovery).toBeNull();
    expect(kept.has(slotKey)).toBe(false);
  });

  it('is offered as before when this computer\'s copy is the one that opens', async () => {
    const b = backend({ local: pkg(500, 'Saved here'), folder: null, status: null });
    crashed(700);
    await useStore.getState().openProject('p-kept');
    expect(page()).toBe('Saved here');
    expect(useStore.getState().recovery).toEqual({ savedAt: 700 });
    expect(kept.has(slotKey)).toBe(true);
    expect(b.saved.every((x) => x.pkg.meta.id === 'p-kept')).toBe(true);
  });
});

describe('a save over a copy this window never read', () => {
  const open = async () => {
    const b = backend({ local: pkg(900, 'Drawn here'), folder: null, status: null });
    await useStore.getState().openProject('p-kept');
    return b;
  };

  it('is sent with the stamp of the copy the window holds', async () => {
    const b = await open();
    useStore.getState().addPage('More');
    await useStore.getState().saveProject();
    expect(b.saved.at(-1)!.known).toBe(900);
    // And the next one with the stamp this save wrote.
    const wrote = b.saved.at(-1)!.pkg.meta.updatedAt;
    useStore.getState().addPage('And more');
    await useStore.getState().saveProject();
    expect(b.saved.at(-1)!.known).toBe(wrote);
  });

  it('two saves at once go one after the other, the second over what the first wrote', async () => {
    // An edit made while a save is still writing the shared folder, and
    // autosave follows it: the window must not be refused by its own save.
    const b = await open();
    useStore.getState().addPage('More');
    const first = useStore.getState().saveProject();
    useStore.getState().addPage('And more');
    const second = useStore.getState().saveProject({ auto: true });
    await Promise.all([first, second]);
    const mine = b.saved.filter((s) => s.pkg.meta.id === 'p-kept');
    expect(mine.length).toBe(2);
    expect(mine[0]!.known).toBe(900);
    expect(mine[1]!.known, "the second save named a copy the first had already replaced").toBe(mine[0]!.pkg.meta.updatedAt);
    expect(useStore.getState().saveConflict).toBeNull();
  });

  it('refused, leaves the work unsaved and says what happened', async () => {
    await open();
    vi.spyOn(ipc, 'saveProject').mockResolvedValue(1234);
    useStore.getState().addPage('More');
    await useStore.getState().saveProject();
    const s = useStore.getState();
    expect(s.saveConflict, 'the refusal went unnoticed').toEqual({ theirs: 1234 });
    expect(s.dirty, 'the work was marked saved').toBe(true);
    expect(s.meta!.updatedAt, 'the window took the stamp of a save that did not happen').toBe(900);
    // Autosave does not keep knocking; closing does not throw the work away.
    const tries = vi.mocked(ipc.saveProject).mock.calls.length;
    await useStore.getState().saveProject({ auto: true });
    expect(vi.mocked(ipc.saveProject).mock.calls.length).toBe(tries);
    await useStore.getState().closeProject();
    expect(useStore.getState().meta?.id, 'the project was closed with its work unsaved').toBe('p-kept');
  });

  it('"save mine" writes over what was shown, and no other', async () => {
    await open();
    const save = vi.spyOn(ipc, 'saveProject').mockResolvedValueOnce(1234).mockResolvedValue(null);
    useStore.getState().addPage('More');
    await useStore.getState().saveProject();
    await useStore.getState().resolveSaveConflict('mine');
    expect(save.mock.calls.at(-1)![1]).toBe(1234);
    expect(useStore.getState().saveConflict).toBeNull();
    expect(useStore.getState().dirty).toBe(false);
  });

  it('"open the other" keeps this window\'s work as a project of its own first', async () => {
    const b = await open();
    const stored = pkg(1234, 'Saved from the other window');
    vi.spyOn(ipc, 'saveProject').mockResolvedValueOnce(1234).mockImplementation(async (p, known) => {
      b.saved.push({ pkg: p, known });
      return null;
    });
    useStore.getState().addPage('More');
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, name: 'This window' } : p)) } }));
    await useStore.getState().saveProject();
    vi.spyOn(ipc, 'loadProject').mockResolvedValue(stored);
    await useStore.getState().resolveSaveConflict('theirs');
    const aside = b.saved.find((s) => s.pkg.meta.id !== 'p-kept');
    expect(aside, "this window's work was thrown away").toBeDefined();
    expect(aside!.pkg.meta.name).toMatch(/^Core upgrade \(this window's copy, /);
    expect((aside!.pkg.document as { pages: { name: string }[] }).pages[0]!.name).toBe('This window');
    expect(page()).toBe('Saved from the other window');
    expect(useStore.getState().saveConflict).toBeNull();
  });
});
