/**
 * What the page counts of itself for its note, and what it calls the last
 * thing it did.
 */
import { describe, expect, it } from 'vitest';

import { pageState, whatChanged } from './pageWatch';
import { useStore } from './store';

type S = ReturnType<typeof useStore.getState>;
const base = useStore.getState();
const meta = { id: 'p-1', name: 'Example', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
const node = (id: string, type: string) => ({ id, type, position: { x: 0, y: 0 }, data: {} });
const edge = (id: string) => ({ id, source: 'a', target: 'b' });
const page = (id: string, nodes: unknown[], edges: unknown[]) => ({ ...base.doc.pages[0]!, id, nodes, edges }) as S['doc']['pages'][number];

describe('what the page counts of itself', () => {
  it('is devices, links and pages across the project, objects on the page in front, and what is running', () => {
    const doc = {
      ...base.doc,
      activePageId: 'two',
      pages: [
        page('one', [node('a', 'device'), node('b', 'device'), node('n', 'note')], [edge('e1')]),
        page('two', [node('c', 'device'), node('z', 'zone')], [edge('e2'), edge('e3')]),
      ],
    } as S['doc'];
    const got = pageState({
      doc,
      session: { id: 's', state: 'running', startedAt: 1 },
      jobs: [
        { id: 1, kind: 'crawl', state: 'running', phase: '', done: 0, total: 1, startedMs: 1 },
        { id: 2, kind: 'sweep', state: 'stopping', phase: '', done: 0, total: 1, startedMs: 1 },
      ],
      sshSessions: [{ id: 'x', status: 'open' }, { id: 'y', status: 'closed' }] as S['sshSessions'],
    });
    expect(got).toMatchObject({ devices: 3, links: 3, pages: 2, inFront: 4, monitoring: true, jobs: 1, shells: 1 });
    // A figure where this engine gives one, and never a made-up one.
    expect(got.heapMb === null || (Number.isInteger(got.heapMb) && got.heapMb > 0)).toBe(true);
  });
});

describe('the last thing the page did, in a word of its own', () => {
  const one = { ...base.doc, activePageId: 'one' };
  const two = { ...base.doc, activePageId: 'two' };
  const at = (over: Partial<S>) => ({ meta, doc: one, session: { id: null, state: 'stopped', startedAt: null }, jobs: [], past: base.past, ...over }) as S;

  it('names a project opened or closed, a page switched to, monitoring and a job started, and asks for the note at once', () => {
    expect(whatChanged(at({ meta: null }), at({}))).toEqual({ action: 'project-opened', write: true });
    expect(whatChanged(at({}), at({ meta: null }))).toEqual({ action: 'project-closed', write: true });
    expect(whatChanged(at({}), at({ meta: { ...meta, id: 'p-2' } }))).toEqual({ action: 'project-opened', write: true });
    expect(whatChanged(at({}), at({ doc: two }))).toEqual({ action: 'page-switch', write: true });
    expect(whatChanged(at({}), at({ session: { id: 's', state: 'running', startedAt: 1 } }))).toEqual({ action: 'monitoring-started', write: true });
    expect(whatChanged(at({ session: { id: 's', state: 'running', startedAt: 1 } }), at({}))).toEqual({ action: 'monitoring-stopped', write: true });
    expect(whatChanged(at({}), at({ jobs: [{ id: 1, kind: 'crawl', state: 'running', phase: '', done: 0, total: 1, startedMs: 1 }] }))).toEqual({ action: 'job-started', write: true });
  });

  it('remembers an edit or an undo without writing for it', () => {
    const step = [{}] as S['past'];
    expect(whatChanged(at({}), at({ past: step }))).toEqual({ action: 'edit', write: false });
    expect(whatChanged(at({ past: step }), at({ past: [] as S['past'] }))).toEqual({ action: 'undo', write: false });
  });

  it('says nothing for what changes many times a second, or with no project open', () => {
    const same = at({});
    expect(whatChanged(same, { ...same, statusMessage: 'x' } as S)).toBeNull();
    expect(whatChanged(at({ meta: null }), at({ meta: null, doc: two }))).toBeNull();
  });

  it('is always a word the log accepts: lower-case letters and dashes', () => {
    const words = [
      whatChanged(at({ meta: null }), at({})),
      whatChanged(at({}), at({ meta: null })),
      whatChanged(at({}), at({ doc: two })),
      whatChanged(at({}), at({ session: { id: 's', state: 'running', startedAt: 1 } })),
      whatChanged(at({ session: { id: 's', state: 'running', startedAt: 1 } }), at({})),
      whatChanged(at({}), at({ past: [{}] as S['past'] })),
    ].map((w) => w!.action);
    for (const word of words) expect(word).toMatch(/^[a-z-]{1,24}$/);
  });
});
