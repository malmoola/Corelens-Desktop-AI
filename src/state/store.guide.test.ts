/**
 * The first-crawl tour: a project made by Map a network carries it, Help
 * shows a tour again from its first step, and a step another tour has is
 * never recorded on this one.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';

import { ipc } from '../lib/ipc';
import { emptyDocument, useStore } from './store';

const meta = { id: 'p-tour', name: 'Tour', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };

afterEach(() => vi.restoreAllMocks());

function stubCreate() {
  const saved: unknown[] = [];
  vi.spyOn(ipc, 'saveProject').mockImplementation(async (pkg) => { saved.push(pkg); return null; });
  vi.spyOn(ipc, 'getSettings').mockResolvedValue({} as never);
  vi.spyOn(ipc, 'listProjects').mockResolvedValue([] as never);
  return saved;
}

describe('the first-crawl tour', () => {
  it('comes with a project made by Map a network, which opens Discover with the seed and starts nothing', async () => {
    const saved = stubCreate();
    const crawl = vi.spyOn(ipc, 'startCrawl');
    useStore.setState({ projectFolderId: null } as never);
    await useStore.getState().mapNetwork(' 192.0.2.1 ');
    const s = useStore.getState();
    expect(s.doc.guide).toEqual({ kind: 'crawl', done: [] });
    expect((saved[0] as { document: { guide?: unknown } }).document.guide).toEqual({ kind: 'crawl', done: [] });
    expect(s.requestedSeed).toBe('192.0.2.1');
    expect(s.panelRequest).toBe('crawl');
    expect(crawl).not.toHaveBeenCalled();
  });

  it('records only its own steps', () => {
    useStore.setState({ meta, doc: { ...emptyDocument(), guide: { kind: 'crawl', done: [] } } });
    useStore.getState().noteGuide('search', 'seed');
    expect(useStore.getState().doc.guide?.done).toEqual(['seed']);
  });

  it('is shown again from its first step, with Help closed and Discover open', () => {
    useStore.setState({ meta, helpOpen: true, panelRequest: null, doc: { ...emptyDocument(), guide: { kind: 'crawl', done: ['seed', 'login'], hidden: true } } });
    useStore.getState().showGuideAgain();
    const s = useStore.getState();
    expect(s.doc.guide).toEqual({ kind: 'crawl', done: [] });
    expect(s.helpOpen).toBe(false);
    expect(s.panelRequest).toBe('crawl');
    expect(s.dirty).toBe(true);
  });

  it('is what a project without a tour is shown', () => {
    useStore.setState({ meta, doc: emptyDocument() });
    useStore.getState().showGuideAgain();
    expect(useStore.getState().doc.guide).toEqual({ kind: 'crawl', done: [] });
  });

  it('leaves the guided sample its own tour', () => {
    useStore.setState({ meta, panelRequest: null, doc: { ...emptyDocument(), guide: { done: ['select'], hidden: true } } });
    useStore.getState().showGuideAgain();
    expect(useStore.getState().doc.guide).toEqual({ done: [] });
    expect(useStore.getState().panelRequest).toBeNull();
  });
});
