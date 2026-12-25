/**
 * A project opens on its diagram, whatever the one before was left on.
 *
 * Which screen is in front (the address register, Racks, Inventory,
 * Settings, the guide), which of the dock's tabs is showing and whether the
 * dock has the canvas's room are the window's, and were left as they stood
 * when a project closed. The next project then opened on the last one's
 * screen: a sample on the guide, an imported project on Settings, and Map a
 * network, which says Discover opens with the seed filled in, behind
 * whichever full screen was last in front.
 */
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';

import { ipc, type ProjectPackage } from '../lib/ipc';
import { emptyDocument, useStore } from './store';

const meta = (id: string) => ({ id, name: `Project ${id}`, customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false });
const pkg = (id: string): ProjectPackage => ({ meta: meta(id), documentVersion: 1, document: emptyDocument() as never });

// The tests run without a browser: a window to listen on and a storage for
// what this machine remembers of its panels are stood in for them.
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

function backend() {
  vi.spyOn(ipc, 'loadProject').mockImplementation(async (id) => pkg(id));
  vi.spyOn(ipc, 'saveProject').mockResolvedValue(null);
  vi.spyOn(ipc, 'getSettings').mockResolvedValue({} as never);
  vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
  vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
}

/** What the rail would mark, read the way the rail reads it. */
function inFront(): string {
  const s = useStore.getState();
  if (s.registerOpen) return 'addresses';
  if (s.toolsOpen) return s.toolsView;
  if (s.helpOpen) return 'guide';
  // The rail marks the open tab's own mode, Monitor for the first one.
  return s.panelOpen ? `dock on ${s.dockTab}` : 'diagram';
}

/** Every place a project can be left on, and how it is got to. */
const PLACES: Record<string, () => void> = {
  'the address register': () => useStore.getState().setRegisterOpen(true),
  Racks: () => useStore.getState().setToolsOpen(true, 'racks'),
  Inventory: () => useStore.getState().setToolsOpen(true, 'lifecycle'),
  Settings: () => useStore.getState().setToolsOpen(true, 'settings'),
  'the guide': () => useStore.getState().setHelpOpen(true),
  Discover: () => { useStore.getState().setDockTab('crawl'); useStore.setState({ panelOpen: true }); },
  'the terminal': () => { useStore.getState().setDockTab('ssh'); useStore.setState({ panelOpen: true }); },
  'the dock with the canvas\'s room': () => { useStore.getState().setDockTab('backup'); useStore.getState().setDockMax(true); },
};

afterEach(async () => {
  useStore.setState({ dirty: false });
  await useStore.getState().closeProject();
  kept.clear();
  vi.restoreAllMocks();
});

describe('the screen a project opens on', () => {
  for (const [name, leaveOn] of Object.entries(PLACES)) {
    it(`is its diagram after a project left on ${name}`, async () => {
      backend();
      await useStore.getState().openProject('p-a');
      leaveOn();
      await useStore.getState().closeProject();

      await useStore.getState().openProject('p-b');
      expect(useStore.getState().meta?.id).toBe('p-b');
      expect(inFront()).toBe('diagram');
      expect(useStore.getState().dockMax, 'the dock still has the canvas\'s room').toBe(false);
    });

    it(`is its diagram for a project made after one left on ${name}`, async () => {
      backend();
      await useStore.getState().openProject('p-a');
      leaveOn();
      await useStore.getState().closeProject();

      await useStore.getState().createProject({ name: 'Made here' });
      expect(useStore.getState().meta?.name).toBe('Made here');
      expect(inFront()).toBe('diagram');
      expect(useStore.getState().dockMax).toBe(false);
    });

    it(`is Discover, with the seed, for Map a network after a project left on ${name}`, async () => {
      backend();
      await useStore.getState().openProject('p-a');
      leaveOn();
      await useStore.getState().closeProject();

      await useStore.getState().mapNetwork('192.0.2.1', null);
      const s = useStore.getState();
      expect(s.registerOpen || s.toolsOpen || s.helpOpen, 'a full screen is in front of Discover').toBe(false);
      expect(s.dockMax).toBe(false);
      expect(s.panelOpen).toBe(true);
      expect(s.panelRequest).toBe('crawl');
      expect(s.requestedSeed).toBe('192.0.2.1');
    });
  }

  it('is the diagram on a first start, where nothing has been opened or folded', async () => {
    backend();
    expect(kept.size).toBe(0);
    await useStore.getState().createProject({ name: 'The first one' });
    expect(inFront()).toBe('diagram');
  });

  it('is the diagram after a tab, or a health count, was asked for in the project before', async () => {
    backend();
    await useStore.getState().openProject('p-a');
    useStore.getState().requestPanelTab('backup');
    useStore.getState().requestDockFilter('down');
    expect(useStore.getState().panelOpen).toBe(true);
    await useStore.getState().closeProject();
    await useStore.getState().openProject('p-b');
    expect(inFront()).toBe('diagram');
  });

  it('has the dock open, on its first tab, where the person opened it', async () => {
    backend();
    await useStore.getState().openProject('p-a');
    useStore.getState().setPanelOpen(true);
    useStore.getState().setDockTab('backup');
    await useStore.getState().closeProject();
    await useStore.getState().openProject('p-b');
    expect(inFront()).toBe('dock on objects');
  });

  it('keeps the dock folded where this machine keeps it folded', async () => {
    backend();
    await useStore.getState().openProject('p-a');
    // Folded by hand, which is remembered; then a tab asked for, which is not.
    useStore.getState().setPanelOpen(false);
    useStore.getState().requestPanelTab('backup');
    await useStore.getState().closeProject();

    await useStore.getState().openProject('p-b');
    expect(inFront()).toBe('diagram');
  });

  it('is left alone when the open project is read again', async () => {
    backend();
    await useStore.getState().openProject('p-a');
    // On its Settings, where a folder chosen for it has it read again.
    useStore.getState().setToolsOpen(true, 'settings');
    await useStore.getState().openProject('p-a');
    expect(inFront()).toBe('settings');
  });
});
