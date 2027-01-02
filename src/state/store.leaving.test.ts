/**
 * Closing a project leaves nothing of it in the window.
 *
 * Two customers' networks are two projects. What one project's runs found,
 * what was copied from its diagram, what its panels were asked — all of it
 * names that customer's devices, and all of it used to still be there when
 * the next project opened: a finished discovery was handed to the next
 * project's review, the collector's last lines were on its Collect tab, and
 * a copy could be pasted across.
 */
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { ipc } from '../lib/ipc';
import { onProjectLeft } from '../lib/projectLeft';
import { keepQuestion, keptQuestion } from '../lib/unsentQuestion';
import { useStore } from './store';

const meta = { id: 'p-a', name: 'Customer A', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };

afterEach(() => vi.restoreAllMocks());

describe('what was asked of the assistant about a project', () => {
  it('goes with the project: a diagnosis asked for, a question in hand, a change waiting, an investigation', async () => {
    vi.spyOn(ipc, 'cancelCrawl').mockResolvedValue(undefined as never);
    vi.spyOn(ipc, 'cancelCollection').mockResolvedValue(undefined as never);
    vi.spyOn(ipc, 'cancelBackup').mockResolvedValue(undefined as never);
    useStore.setState({ meta, dirty: false });
    // Diagnose chosen on a device: the panel is asked to start a run.
    useStore.getState().requestDiagnose({ scope: 'device', device: 'CORE-A-01' } as never, true);
    useStore.setState({
      aiChatContext: 'About: CORE-A-01',
      aiChatDraft: 'why is its uplink flapping',
      aiChanges: { c1: { id: 'c1', status: 'pending', device: 'CORE-A-01' } as never },
      approvalOpen: 'c1',
      investigations: { items: [{ id: 'i1', state: 'proposed', devices: ['CORE-A-01'] } as never], live: { projectId: 'p-a', devices: ['CORE-A-01'], startedMs: 1, untilMs: 2 }, waiting: ['i1'], summaries: {}, chatTotal: null },
    });
    expect(useStore.getState().diagnoseRequest?.start).toBe(true);

    await useStore.getState().closeProject();

    const after = useStore.getState();
    // Left in place, the request started the same run again, on its own,
    // the next time any project opened in the window.
    expect(after.diagnoseRequest, 'the next project to open would be diagnosed unasked').toBeNull();
    expect(after.diagnoseOpen).toBe(false);
    expect(after.aiChatContext, "the next project's first question would carry this device's name").toBeNull();
    expect(after.aiChatDraft).toBeNull();
    expect(after.aiChanges).toEqual({});
    expect(after.approvalOpen).toBeNull();
    expect(after.investigations, "the next project would show this one's investigation, its costs and live session").toEqual({ items: [], live: null, waiting: [], summaries: {}, chatTotal: null });
  });
});

describe('a question written for the assistant and not sent', () => {
  const kept = new Map<string, string>();
  const had = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  beforeAll(() => Object.defineProperty(globalThis, 'localStorage', {
    configurable: true,
    value: { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) },
  }));
  afterAll(() => {
    if (had) Object.defineProperty(globalThis, 'localStorage', had);
    else delete (globalThis as { localStorage?: unknown }).localStorage;
  });
  beforeEach(() => {
    kept.clear();
    vi.spyOn(ipc, 'cancelCrawl').mockResolvedValue(undefined as never);
    vi.spyOn(ipc, 'cancelCollection').mockResolvedValue(undefined as never);
    vi.spyOn(ipc, 'cancelBackup').mockResolvedValue(undefined as never);
    useStore.setState({ meta, dirty: false, aiChatOpen: false, aiChatContext: 'CORE-A-01', aiChatDraft: null, aiChatReturn: null });
    keepQuestion('p-a', { text: 'why is its uplink flapping', context: 'CORE-A-01' });
  });

  it('is there again, with what it was about, however the project was closed', async () => {
    await useStore.getState().closeProject();
    expect(useStore.getState().aiChatContext, 'nothing is in hand for whichever project opens next').toBeNull();
    expect(useStore.getState().takeUnsentQuestion('p-a')).toBe('why is its uplink flapping');
    expect(useStore.getState().aiChatContext).toBe('CORE-A-01');
    // The chat was closed when the project was left, and stays so.
    expect(useStore.getState().aiChatOpen).toBe(false);
  });

  it('has its chat open again where the chat itself sent the person to Settings', async () => {
    await useStore.getState().openAppSettingsFromProject('ai', true);
    expect(useStore.getState()).toMatchObject({ meta: null, appSettings: 'ai', aiChatContext: null });
    expect(useStore.getState().takeUnsentQuestion('p-a')).toBe('why is its uplink flapping');
    expect(useStore.getState()).toMatchObject({ aiChatOpen: true, aiChatContext: 'CORE-A-01', aiChatReturn: null });
  });

  it('brings back what it was to be about when nothing was written yet', async () => {
    keepQuestion('p-a', { text: 'a question Corelens wrote', context: null, drafted: true });
    expect(keptQuestion('p-a')?.drafted).toBe(true);
    keepQuestion('p-a', { text: 'my own', context: null, drafted: false });
    expect(keptQuestion('p-a')?.drafted).toBeUndefined();
    keepQuestion('p-a', { text: '', context: 'CORE-A-01' });
    await useStore.getState().closeProject();
    expect(useStore.getState().takeUnsentQuestion('p-a')).toBe('');
    expect(useStore.getState().aiChatContext, 'the device the chat was opened on').toBe('CORE-A-01');
  });

  it('is not shown in another project, and is still its own project’s after one was open', async () => {
    await useStore.getState().closeProject();
    expect(useStore.getState().takeUnsentQuestion('p-b')).toBe('');
    expect(useStore.getState().aiChatContext).toBeNull();
    expect(useStore.getState().takeUnsentQuestion('p-a')).toBe('why is its uplink flapping');
  });

  it('gives way to what the chat is asked about as the project opens', async () => {
    await useStore.getState().closeProject();
    useStore.setState({ aiChatContext: 'EDGE-B-02' });
    useStore.getState().takeUnsentQuestion('p-a');
    expect(useStore.getState().aiChatContext).toBe('EDGE-B-02');
  });

  it('is gone once it is sent or cleared, and with its project', async () => {
    keepQuestion('p-a', { text: '  ', context: null });
    expect(kept.size).toBe(0);
    keepQuestion('p-a', { text: 'why', context: null });
    vi.spyOn(ipc, 'deleteProject').mockResolvedValue(undefined as never);
    vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
    await useStore.getState().closeProject();
    await useStore.getState().deleteProject('p-a');
    expect(keptQuestion('p-a')).toBeNull();
  });
});

describe('closing a project', () => {
  it('ends its jobs and drops everything they found, asked and copied', async () => {
    const cancelled: string[] = [];
    vi.spyOn(ipc, 'cancelCrawl').mockImplementation(async () => { cancelled.push('crawl'); });
    vi.spyOn(ipc, 'cancelCollection').mockImplementation(async () => { cancelled.push('collection'); });
    vi.spyOn(ipc, 'cancelBackup').mockImplementation(async () => { cancelled.push('backup'); });
    let forgotten = 0;
    onProjectLeft(() => { forgotten += 1; });

    // One device on the page, selected the way the canvas marks it.
    const device = { id: 'n1', type: 'device', position: { x: 0, y: 0 }, selected: true, data: { label: 'CORE-A-01', deviceClass: 'switch', address: '192.0.2.1' } };
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [device as never] } : p)) } }));
    useStore.getState().copySelection();
    expect(useStore.getState().canPaste(), 'the copy was taken').toBe(true);

    useStore.setState({
      meta,
      dirty: false,
      pendingCrawlResult: { devices: [{ address: '192.0.2.1' }], notVisited: [], failures: [], cancelled: false } as never,
      discoverRun: { runId: 'col-1' } as never,
      discoverDevices: { runId: 'col-1', rows: new Map([['dev-1', { id: 'dev-1', address: '192.0.2.1', name: 'CORE-A-01' }]]), sweeps: [], ended: false } as never,
      collectionRun: { busy: true, live: ['Collecting 192.0.2.1'], finished: null } as never,
      tracertRun: { ...useStore.getState().tracertRun, hops: [{ ip: '192.0.2.254' }] as never },
      jobs: [{ id: 1, kind: 'crawl', state: 'running', phase: 'Visiting 192.0.2.1', done: 0, total: null }] as never,
      pathQuestion: { to: '192.0.2.77', app: '', protocol: 'tcp', port: '443', vrf: 'CUSTOMER-A' },
      tracertRequest: '192.0.2.77',
      tracertTo: '192.0.2.77',
      backupHandover: { addresses: ['192.0.2.1'] } as never,
      canvasFilter: 'core-a' as never,
      statusMessage: 'Backed up CORE-A-01',
      drawer: { kind: 'finding' } as never,
      drawerPinned: true,
    });

    await useStore.getState().closeProject();

    const after = useStore.getState();
    expect(cancelled.sort()).toEqual(['backup', 'collection', 'crawl']);
    expect(forgotten, 'each panel was told to forget its own').toBe(1);
    expect(after.meta).toBeNull();
    expect(after.pendingCrawlResult).toBeNull();
    expect(after.discoverRun).toBeNull();
    expect(after.discoverDevices, "the next project would list this one's devices").toBeNull();
    expect(after.collectionRun).toEqual({ busy: false, live: [], finished: null });
    expect(after.tracertRun.hops).toBeNull();
    expect(after.jobs).toEqual([]);
    expect(after.pathQuestion).toEqual({ to: '', app: '', protocol: 'tcp', port: '', vrf: '' });
    expect(after.tracertRequest, "the next project's Tracert tab would trace to this one's address").toBeNull();
    expect(after.tracertTo, "the next project's Tracert tab would show this one's address").toBeNull();
    expect(after.backupHandover).toBeNull();
    expect(after.canvasFilter).toBeNull();
    expect(after.statusMessage).toBeNull();
    expect(after.drawer).toBeNull();
    expect(after.drawerPinned).toBe(false);
    expect(after.canPaste(), 'a copy from one project can be pasted into the next').toBe(false);
    // Nothing of the first project is anywhere in what is left.
    const left = JSON.stringify({ ...after, doc: undefined, projects: undefined }, (_k, v) => (v instanceof Map ? [...v] : typeof v === 'function' ? undefined : v));
    expect(left).not.toContain('192.0.2.');
    expect(left).not.toContain('CUSTOMER-A');
  });
});
