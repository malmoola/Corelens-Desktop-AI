/**
 * One project kept in a company folder, open on two machines at once.
 *
 * Two copies of the application, each with a store and a database of its
 * own, over one folder. The folder answers as the backend's `write_kept` and
 * `take_lock` do: a write goes over the copy the machine last read and over
 * no other, and everybody who has the project open is named to the others.
 *
 * An autosave used to put one engineer's copy in place of the other's, on
 * its own clock, and the one whose work went heard nothing of it.
 */
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';

import type { KeptStatus, LockView, ProjectPackage } from '../lib/ipc';

type Copy = { meta: ProjectPackage['meta']; document: { pages: { name: string }[] }; savedBy: Who; setAside: number[] };
type Who = { engineer: string; machine: string };

const DIR = '/shared/core-upgrade';

/** The folder both machines see. */
function sharedFolder() {
  return { copy: null as Copy | null, holder: null as Who | null, also: [] as Who[], away: false, writes: 0, looks: 0, silent: null as Promise<void> | null };
}
type Folder = ReturnType<typeof sharedFolder>;
const same = (a: Who | null, b: Who) => a?.engineer === b.engineer && a.machine === b.machine;

async function machine(who: Who, folder: Folder) {
  vi.resetModules();
  const { ipc } = await import('../lib/ipc');
  const { useStore } = await import('./store');
  const db = new Map<string, ProjectPackage>();
  let seen: number | null = null;
  let kept = false;
  const lock = (): LockView => {
    if (!folder.holder || same(folder.holder, who)) {
      folder.holder = who;
      folder.also = folder.also.filter((x) => !same(x, who));
    } else if (!folder.also.some((x) => same(x, who))) folder.also.push(who);
    const others = folder.also.filter((x) => !same(x, who)).map((x) => ({ ...x, sinceMs: 10 }));
    return { ...folder.holder, sinceMs: 5, seenMs: 5, mine: same(folder.holder, who), stale: false, others };
  };
  const status = (): KeptStatus => ({
    folder: DIR,
    exists: !folder.away && folder.copy !== null,
    updatedAt: folder.away ? null : (folder.copy?.meta.updatedAt ?? null),
    problem: folder.away ? `${DIR} is not there` : null,
    name: folder.copy?.meta.name ?? null,
    savedBy: folder.copy?.savedBy ?? null,
    setAside: folder.copy?.setAside ?? [],
    seenAt: seen,
    lock: null,
  });
  vi.spyOn(ipc, 'saveProject').mockImplementation(async (p, known) => {
    const had = db.get(p.meta.id);
    if (known != null && had && had.meta.updatedAt !== known) return had.meta.updatedAt;
    db.set(p.meta.id, JSON.parse(JSON.stringify(p)) as ProjectPackage);
    return null;
  });
  vi.spyOn(ipc, 'loadProject').mockImplementation(async (id) => db.get(id) ?? null);
  vi.spyOn(ipc, 'listProjects').mockImplementation(async () => [...db.values()].map((p) => p.meta));
  vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
  vi.spyOn(ipc, 'getSettings').mockImplementation(async () => (kept ? { projectFolder: DIR, sharedProjectsFolder: '/shared' } : {}) as never);
  vi.spyOn(ipc, 'keptProjectStatus').mockImplementation(async () => status());
  vi.spyOn(ipc, 'noteKeptSeen').mockImplementation(async (_id, at) => void (seen = at));
  vi.spyOn(ipc, 'readKeptProject').mockImplementation(async () => ({
    text: JSON.stringify({ meta: folder.copy!.meta, documentVersion: 1, document: folder.copy!.document }),
    placed: { workspaceId: 'ws-example', made: false, madeLocalOnly: false, keptAssistantsOut: false },
  }));
  vi.spyOn(ipc, 'keepProject').mockImplementation(async (_id, json, _yaml, known, chosen) => {
    if (folder.away) throw new Error(`${DIR} is not there: the shared folder has moved, or is not connected`);
    const there = folder.copy;
    if (there && there.meta.updatedAt !== known) {
      return { folder: DIR, refused: there.meta.updatedAt, refusedBy: there.savedBy, unreadableKept: null, lock: lock() };
    }
    const p = JSON.parse(json) as Copy;
    folder.copy = { meta: p.meta, document: p.document, savedBy: who, setAside: [...(there?.setAside ?? []), ...(chosen && there ? [there.meta.updatedAt] : [])] };
    folder.writes += 1;
    seen = p.meta.updatedAt;
    return { folder: DIR, refused: null, refusedBy: null, unreadableKept: null, lock: lock() };
  });
  vi.spyOn(ipc, 'keepProjectLock').mockImplementation(async () => {
    folder.looks += 1;
    if (folder.silent) await folder.silent;
    return folder.away ? null : lock();
  });
  vi.spyOn(ipc, 'releaseProjectLock').mockImplementation(async () => {
    if (same(folder.holder, who)) folder.holder = null;
    folder.also = folder.also.filter((x) => !same(x, who));
  });
  const s = useStore.getState;
  return {
    s,
    db,
    /** The project as it was brought here, read from the folder at `at`. */
    has: (p: ProjectPackage, at: number) => {
      db.set(p.meta.id, p);
      seen = at;
      kept = true;
    },
    pages: () => s().doc.pages.map((p) => p.name),
    /** Projects kept aside here, by name, with their pages. */
    asides: () => [...db.values()].filter((p) => p.meta.id !== 'p-team').map((p) => ({ name: p.meta.name, pages: (p.document as Copy['document']).pages.map((x) => x.name) })),
  };
}
type Machine = Awaited<ReturnType<typeof machine>>;

const settle = async () => {
  for (let n = 0; n < 30; n += 1) await Promise.resolve();
  await new Promise((r) => setTimeout(r, 0));
  for (let n = 0; n < 30; n += 1) await Promise.resolve();
};
/** Stamps are clock readings: two saves in one millisecond look alike. */
const tick = () => new Promise((r) => setTimeout(r, 3));

const slots = new Map<string, string>();
const stoodIn = {
  window: { addEventListener: () => undefined, removeEventListener: () => undefined },
  localStorage: { getItem: (k: string) => slots.get(k) ?? null, setItem: (k: string, v: string) => void slots.set(k, v), removeItem: (k: string) => void slots.delete(k) },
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

const open: Machine[] = [];
/** Sam and Casey, both with the project open as it was saved at 100. */
async function twoEngineers() {
  const folder = sharedFolder();
  const sam = await machine({ engineer: 'sam', machine: 'laptop-1' }, folder);
  const casey = await machine({ engineer: 'casey', machine: 'desk-9' }, folder);
  const doc = JSON.parse(JSON.stringify(sam.s().doc)) as Copy['document'];
  const meta = { id: 'p-team', name: 'Core upgrade', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 100, archived: false };
  folder.copy = { meta, document: doc, savedBy: { engineer: 'sam', machine: 'laptop-1' }, setAside: [] };
  for (const who of [sam, casey]) {
    who.has({ meta, documentVersion: 1, document: doc as never }, 100);
    await who.s().openProject('p-team');
  }
  open.push(sam, casey);
  return { folder, sam, casey };
}
afterEach(async () => {
  for (const m of open.splice(0)) {
    m.s().answerCopyQuestion('later');
    await settle();
    await m.s().closeProject();
  }
  vi.restoreAllMocks();
  slots.clear();
});
const inFolder = (folder: Folder) => folder.copy!.document.pages.map((p) => p.name);

describe('a save where a colleague has saved since', () => {
  it('leaves their copy as it is, keeps the work here, and asks at once', async () => {
    const { folder, sam, casey } = await twoEngineers();
    casey.s().addPage('Drawn by Casey');
    await casey.s().saveProject();
    const theirs = folder.copy!.meta.updatedAt;
    await tick();
    sam.s().addPage('Drawn by Sam');
    await sam.s().saveProject({ auto: true });
    await settle();
    expect(inFolder(folder), "an autosave put Sam's copy in place of Casey's").toContain('Drawn by Casey');
    expect(folder.copy!.meta.updatedAt).toBe(theirs);
    expect((sam.db.get('p-team')!.document as Copy['document']).pages.map((p) => p.name), 'the work is not kept here').toContain('Drawn by Sam');
    expect(sam.s().dirty, 'it is saved, on this computer').toBe(false);
    expect(sam.s().copyQuestion).toMatchObject({ kind: 'saving', name: 'Core upgrade', sharedAt: theirs, savedBy: 'casey on desk-9' });
    expect(sam.s().sharedAhead).toMatchObject({ at: theirs, by: 'casey on desk-9' });
  });

  it('put off, saves here and nowhere else, asks no more by itself, and asks again at a save by hand', async () => {
    const { folder, sam, casey } = await twoEngineers();
    casey.s().addPage('Drawn by Casey');
    await casey.s().saveProject();
    await tick();
    sam.s().addPage('Drawn by Sam');
    await sam.s().saveProject({ auto: true });
    await settle();
    sam.s().answerCopyQuestion('later');
    await settle();
    const writes = folder.writes;
    sam.s().addPage('More by Sam');
    await sam.s().saveProject({ auto: true });
    await settle();
    expect(folder.writes, 'an autosave went on writing to the folder').toBe(writes);
    expect(sam.s().copyQuestion, 'asked again without a press').toBeNull();
    expect(sam.s().sharedAhead, 'nothing says the work is on this computer only').not.toBeNull();
    expect((sam.db.get('p-team')!.document as Copy['document']).pages.map((p) => p.name)).toContain('More by Sam');
    await sam.s().saveProject();
    await settle();
    expect(sam.s().copyQuestion?.kind).toBe('saving');
    expect(folder.writes).toBe(writes);
  });

  it("answered with this computer's copy, writes it and keeps the colleague's as a project of its own", async () => {
    const { folder, sam, casey } = await twoEngineers();
    casey.s().addPage('Drawn by Casey');
    await casey.s().saveProject();
    const theirs = folder.copy!.meta.updatedAt;
    await tick();
    sam.s().addPage('Drawn by Sam');
    await sam.s().saveProject({ auto: true });
    await settle();
    sam.s().answerCopyQuestion('local');
    await settle();
    expect(inFolder(folder)).toContain('Drawn by Sam');
    expect(sam.asides(), "Casey's copy is nowhere on Sam's computer").toEqual([{ name: expect.stringMatching(/^Core upgrade \(shared copy, /), pages: expect.arrayContaining(['Drawn by Casey']) }]);
    expect(sam.s().sharedAhead).toBeNull();
    expect(folder.copy!.setAside, 'the folder does not say whose copy was set aside').toEqual([theirs]);

    // Casey, whose copy was not chosen: the next autosave is refused in
    // turn, and says so.
    await tick();
    casey.s().addPage('More by Casey');
    await casey.s().saveProject({ auto: true });
    await settle();
    expect(casey.s().copyQuestion).toMatchObject({ kind: 'saving', savedBy: 'sam on laptop-1' });
    expect(inFolder(folder)).toContain('Drawn by Sam');
  });

  it('answered with the shared copy, opens it and keeps what was here, the unsaved included', async () => {
    const { folder, sam, casey } = await twoEngineers();
    casey.s().addPage('Drawn by Casey');
    await casey.s().saveProject();
    await tick();
    sam.s().addPage('Drawn by Sam');
    await sam.s().saveProject({ auto: true });
    await settle();
    sam.s().addPage('Under the question');
    sam.s().answerCopyQuestion('shared');
    await settle();
    await settle();
    expect(sam.s().meta?.id).toBe('p-team');
    expect(sam.pages()).toContain('Drawn by Casey');
    expect(sam.pages()).not.toContain('Drawn by Sam');
    expect(sam.asides()).toEqual([{ name: expect.stringMatching(/^Core upgrade \(this computer's copy, /), pages: expect.arrayContaining(['Drawn by Sam', 'Under the question']) }]);
    expect(sam.s().sharedAhead).toBeNull();
    // From here on Sam's saves go to the folder again.
    await tick();
    sam.s().addPage('On top of theirs');
    await sam.s().saveProject({ auto: true });
    expect(inFolder(folder)).toEqual(expect.arrayContaining(['Drawn by Casey', 'On top of theirs']));
  });

  it('a copy that was not chosen is not replaced in silence on the computer it came from', async () => {
    // Casey saved and closed; Sam's copy was then chosen over it. Opened
    // again, Casey's machine took the folder's copy for a later state of
    // its own and Casey's work was nowhere.
    const { folder, sam, casey } = await twoEngineers();
    casey.s().addPage('Drawn by Casey');
    await casey.s().saveProject();
    await casey.s().closeProject();
    await tick();
    sam.s().addPage('Drawn by Sam');
    await sam.s().saveProject({ auto: true });
    await settle();
    sam.s().answerCopyQuestion('local');
    await settle();
    const opening = casey.s().openProject('p-team');
    await settle();
    expect(casey.s().copyQuestion, "Casey's work went without a word").toMatchObject({ kind: 'opening', savedBy: 'sam on laptop-1' });
    casey.s().answerCopyQuestion('shared');
    await opening;
    expect(casey.pages()).toContain('Drawn by Sam');
    expect(casey.asides()).toEqual([{ name: expect.stringMatching(/this computer's copy/), pages: expect.arrayContaining(['Drawn by Casey']) }]);
    expect(inFolder(folder)).toContain('Drawn by Sam');
  });

  it('closing meanwhile closes: the work is here, and the next opening asks', async () => {
    const { sam, casey } = await twoEngineers();
    casey.s().addPage('Drawn by Casey');
    await casey.s().saveProject();
    await tick();
    sam.s().addPage('Drawn by Sam');
    await sam.s().closeProject();
    expect(sam.s().meta).toBeNull();
    expect(sam.s().copyQuestion).toBeNull();
    const opening = sam.s().openProject('p-team');
    await settle();
    expect(sam.s().copyQuestion).toMatchObject({ kind: 'opening' });
    sam.s().answerCopyQuestion('later');
    await opening;
  });
});

describe('who else has the project open', () => {
  it('is said to both: to the one who came second, and to the one who holds the lock', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      const { sam, casey } = await twoEngineers();
      expect(casey.s().sharedNotice).toMatch(/^sam on laptop-1 has this project open/);
      expect(sam.s().sharedNotice).toBeNull();
      await vi.advanceTimersByTimeAsync(20_000);
      expect(sam.s().sharedNotice, 'the holder of the lock never hears of the other').toMatch(/^casey on desk-9 also has this project open/);
      await casey.s().closeProject();
      await vi.advanceTimersByTimeAsync(20_000);
      expect(sam.s().sharedNotice).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('unsaved work of a session that ended early, still on offer', () => {
  /** Sam's window comes back with work from before a crash on the banner,
   *  nobody answers it, and Casey saves meanwhile. */
  const offeredAndRefused = async () => {
    const { sam, casey } = await twoEngineers();
    await sam.s().closeProject();
    const lost = { ...sam.s().doc, pages: [{ ...sam.s().doc.pages[0]!, name: 'Before the crash' }] };
    slots.set('corelens.recovery.p-team', JSON.stringify({ savedAt: 150, details: { name: 'Core upgrade, renamed' }, document: lost }));
    await sam.s().openProject('p-team');
    expect(sam.s().recovery).toEqual({ savedAt: 150 });
    // The two machines share this stand-in for the browser's storage, and
    // Casey's save clears Casey's slot: Sam's is put back.
    const slot = slots.get('corelens.recovery.p-team')!;
    casey.s().addPage('Drawn by Casey');
    await casey.s().saveProject();
    slots.set('corelens.recovery.p-team', slot);
    await tick();
    sam.s().addPage('Drawn by Sam');
    await sam.s().saveProject({ auto: true });
    await settle();
    expect(sam.s().copyQuestion?.kind).toBe('saving');
    return { sam };
  };

  it('is kept as a project of its own when the shared copy is chosen', async () => {
    const { sam } = await offeredAndRefused();
    sam.s().answerCopyQuestion('shared');
    await settle();
    await settle();
    expect(sam.pages()).toContain('Drawn by Casey');
    const unsaved = sam.asides().find((p) => p.pages.includes('Before the crash'));
    expect(unsaved, 'the work that was on offer is nowhere').toBeDefined();
    expect(unsaved!.name).toMatch(/^Core upgrade, renamed \(unsaved work, /);
    expect(sam.asides().some((p) => p.pages.includes('Drawn by Sam'))).toBe(true);
    expect(sam.s().statusMessage).toContain(unsaved!.name);
    expect(sam.s().recovery).toBeNull();
    expect(slots.has('corelens.recovery.p-team')).toBe(false);
  });

  it('stays on offer, with nothing changed, where it cannot be kept', async () => {
    const { sam } = await offeredAndRefused();
    const set = sam.db.set.bind(sam.db);
    sam.db.set = (id, p) => {
      if (id !== 'p-team') throw new Error('database is locked');
      return set(id, p);
    };
    sam.s().answerCopyQuestion('shared');
    await settle();
    await settle();
    sam.db.set = set;
    expect(sam.pages()).toContain('Drawn by Sam');
    expect(sam.s().recovery).toEqual({ savedAt: 150 });
    expect(slots.get('corelens.recovery.p-team')).toContain('Before the crash');
    expect(sam.s().sharedAhead).not.toBeNull();
  });
});

describe('a shared folder that is slow, or has stopped answering', () => {
  it('is not asked again while the last look at it is unanswered', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    let answer: () => void = () => undefined;
    try {
      const { folder, sam, casey } = await twoEngineers();
      await casey.s().closeProject();
      await vi.advanceTimersByTimeAsync(20_000);
      folder.silent = new Promise((r) => { answer = r; });
      const before = folder.looks;
      await vi.advanceTimersByTimeAsync(20_000 * 10);
      expect(folder.looks - before, 'each look holds a thread of the backend for as long as the share is silent').toBe(1);
      folder.silent = null;
      answer();
      await settle();
      await vi.advanceTimersByTimeAsync(20_000);
      expect(folder.looks - before, 'looked at again once it answers').toBe(2);
      expect(sam.s().meta?.id).toBe('p-team');
    } finally {
      answer();
      vi.useRealTimers();
    }
  });

  it('is not written the copy from the opening over a save made since', async () => {
    const { folder, sam } = await twoEngineers();
    folder.away = true;
    sam.s().addPage('Drawn without the folder');
    await sam.s().saveProject();
    await sam.s().closeProject();
    folder.away = false;
    let answer: () => void = () => undefined;
    folder.silent = new Promise((r) => { answer = r; });
    const opening = sam.s().openProject('p-team');
    await settle();
    expect(sam.s().meta?.id, 'the project is on screen before the folder has answered').toBe('p-team');
    await tick();
    sam.s().addPage('Drawn while it opened');
    await sam.s().saveProject({ auto: true });
    expect(inFolder(folder)).toContain('Drawn while it opened');
    folder.silent = null;
    answer();
    await opening;
    expect(inFolder(folder), 'the older copy was put over the newer').toContain('Drawn while it opened');
    expect(folder.copy!.meta.updatedAt).toBe(sam.s().meta!.updatedAt);
    expect(sam.s().statusMessage ?? '', 'something is said that did not happen').not.toMatch(/is in it now/);
  });

  it('still has the work of a session that ended early on offer, and a save meanwhile leaves it', async () => {
    const { folder, sam } = await twoEngineers();
    await sam.s().closeProject();
    slots.set('corelens.recovery.p-team', JSON.stringify({ savedAt: 150, document: { ...sam.s().doc, pages: [{ ...sam.s().doc.pages[0]!, name: 'Before the crash' }] } }));
    let answer: () => void = () => undefined;
    folder.silent = new Promise((r) => { answer = r; });
    const opening = sam.s().openProject('p-team');
    await settle();
    sam.s().addPage('Drawn while it opened');
    await sam.s().saveProject({ auto: true });
    folder.silent = null;
    answer();
    await opening;
    expect(sam.s().recovery).toEqual({ savedAt: 150 });
    expect(slots.get('corelens.recovery.p-team')).toContain('Before the crash');
  });
});

describe('a shared folder that is away for a while', () => {
  it('keeps the save here; a colleague saving meanwhile is asked about, not taken over it', async () => {
    const { folder, sam, casey } = await twoEngineers();
    await casey.s().closeProject();
    folder.away = true;
    sam.s().addPage('Drawn without the folder');
    await sam.s().saveProject();
    expect(sam.s().statusMessage ?? '').toMatch(/not to the shared folder/);
    await sam.s().closeProject();
    folder.away = false;
    await tick();
    await casey.s().openProject('p-team');
    casey.s().addPage('Drawn by Casey');
    await casey.s().saveProject();
    const opening = sam.s().openProject('p-team');
    await settle();
    expect(sam.s().copyQuestion).toMatchObject({ kind: 'opening' });
    sam.s().answerCopyQuestion('later');
    await opening;
  });

  it('is written what it missed as soon as the project opens with it back', async () => {
    const { folder, sam } = await twoEngineers();
    folder.away = true;
    sam.s().addPage('Drawn without the folder');
    await sam.s().saveProject();
    await sam.s().closeProject();
    folder.away = false;
    await sam.s().openProject('p-team');
    expect(sam.s().copyQuestion).toBeNull();
    expect(inFolder(folder)).toContain('Drawn without the folder');
    expect(folder.copy!.setAside).toEqual([]);
  });
});

describe('the question about two copies, put off', () => {
  it('opens nothing, writes nothing, and leaves both copies and no lock', async () => {
    const { folder, sam, casey } = await twoEngineers();
    casey.s().addPage('Drawn by Casey');
    await casey.s().saveProject();
    await tick();
    sam.s().addPage('Drawn by Sam');
    await sam.s().closeProject();
    const before = { folder: JSON.stringify(folder.copy), here: JSON.stringify([...sam.db]) };
    const opening = sam.s().openProject('p-team');
    await settle();
    expect(sam.s().copyQuestion).not.toBeNull();
    sam.s().answerCopyQuestion('later');
    await opening;
    expect(sam.s().meta, 'a copy was opened all the same').toBeNull();
    expect(sam.s().copyQuestion).toBeNull();
    expect({ folder: JSON.stringify(folder.copy), here: JSON.stringify([...sam.db]) }).toEqual(before);
    expect(same(folder.holder, { engineer: 'sam', machine: 'laptop-1' })).toBe(false);
    expect(sam.s().settings.projectFolder, 'the folder of a project that is not open').toBeNull();
    expect(sam.s().statusMessage ?? '').toMatch(/Core upgrade.*was not opened/);
  });
});
