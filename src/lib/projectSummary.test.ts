import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';

import { readSummary, rememberSummary, rememberUnchecked, summarise } from './projectSummary';
import type { HealthStatus } from '../types/domain';

const node = (id: string, deviceType: string, extra: Record<string, unknown> = {}) => ({ id, type: 'device', data: { label: id, deviceType, ...extra } });
const note = { id: 'n', type: 'note', data: { text: 'spare' } };

describe('what a project\'s card says of it', () => {
  const page = {
    nodes: [
      node('sw1', 'access-switch'), node('sw2', 'access-switch'), node('fw', 'firewall'),
      node('room', 'zone'), node('vlan', 'zone', { boundaryKind: 'vlan' }), node('box', 'rectangle'), node('words', 'text'), node('isp', 'cloud'),
      note,
    ],
    edges: [{}, {}],
  };
  const status: Record<string, HealthStatus> = { sw1: 'healthy', sw2: 'down', isp: 'down' };
  const statusOf = (id: string): HealthStatus => status[id] ?? 'unknown';

  it('counts the devices, and no section, boundary, box or line of text among them', () => {
    const got = summarise({ pages: [page as never], probes: [] }, statusOf, 5);
    expect(got).toMatchObject({ devices: 3, links: 2, pages: 1, healthy: 1, down: 1, warning: 0, unknown: 1 });
  });

  it('counts a shape a check was put on by that check, and still not as a device', () => {
    const got = summarise({ pages: [page as never], probes: [{ objectId: 'isp' }] }, statusOf, 5);
    expect(got).toMatchObject({ devices: 3, healthy: 1, down: 2, unknown: 1 });
  });

  it('reads a document from before there were pages the same way', () => {
    const got = summarise({ nodes: page.nodes as never, edges: page.edges }, statusOf, 5);
    expect(got).toMatchObject({ devices: 3, links: 2, pages: 1, unknown: 1 });
  });
});

describe('what a card keeps of the checks', () => {
  const kept = new Map<string, string>();
  const had = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  beforeAll(() => {
    Object.defineProperty(globalThis, 'localStorage', {
      value: { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) },
      configurable: true,
    });
  });
  afterAll(() => {
    if (had) Object.defineProperty(globalThis, 'localStorage', had);
    else delete (globalThis as Record<string, unknown>).localStorage;
  });
  beforeEach(() => kept.clear());

  const doc = (...ids: string[]) => ({ pages: [{ nodes: ids.map((id) => node(id, 'access-switch')), edges: [] }] });
  const eight = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'];
  const running = (id: string): HealthStatus => (id === 'a' ? 'healthy' : 'down');
  const stopped = (): HealthStatus => 'unknown';

  it('says nothing of the checks until one has answered', () => {
    rememberUnchecked('p', doc(...eight), 10);
    expect(readSummary('p')).toMatchObject({ devices: 8, checkedAt: null });
  });

  it('keeps what they last said, and when, through a save made after they stopped', () => {
    rememberSummary('p', summarise(doc(...eight), running, 100));
    rememberSummary('p', summarise(doc(...eight, 'new'), stopped, 200));
    expect(readSummary('p')).toMatchObject({ devices: 9, healthy: 1, down: 7, unknown: 1, at: 200, checkedAt: 100 });
  });

  it('takes the next thing they say in its place', () => {
    rememberSummary('p', summarise(doc(...eight), running, 100));
    rememberSummary('p', summarise(doc(...eight), () => 'healthy', 300));
    expect(readSummary('p')).toMatchObject({ healthy: 8, down: 0, checkedAt: 300 });
  });

  it('says it of the devices still there when one is deleted', () => {
    rememberSummary('p', summarise(doc(...eight), running, 100));
    rememberSummary('p', summarise(doc(...eight.slice(0, 7)), stopped, 200));
    expect(readSummary('p')).toMatchObject({ devices: 7, healthy: 1, down: 6, unknown: 0, checkedAt: 100 });
    rememberSummary('p', summarise(doc('b', 'c', 'new'), stopped, 300));
    expect(readSummary('p')).toMatchObject({ devices: 3, healthy: 0, down: 2, unknown: 1, checkedAt: 100 });
  });

  it('takes away the one deleted, not one that never answered', () => {
    rememberSummary('p', summarise(doc('a', 'b', 'c'), (id) => (id === 'c' ? 'unknown' : running(id)), 100));
    rememberSummary('p', summarise(doc('a', 'c'), stopped, 200));
    expect(readSummary('p')).toMatchObject({ healthy: 1, down: 0, unknown: 1, checkedAt: 100 });
  });

  it('lets it go when nothing it was about is left', () => {
    rememberSummary('p', summarise(doc(...eight), running, 100));
    rememberSummary('p', summarise(doc('new', 'newer'), stopped, 200));
    expect(readSummary('p')).toMatchObject({ devices: 2, healthy: 0, down: 0, unknown: 2, checkedAt: null });
  });

  it('keeps a line that does not say which devices, while the project still has as many', () => {
    kept.set('corelens.summary.p', JSON.stringify({ devices: 8, links: 7, pages: 1, healthy: 1, warning: 0, down: 7, unknown: 0, at: 50 }));
    rememberUnchecked('p', doc(...eight), 60);
    expect(readSummary('p')).toMatchObject({ healthy: 1, down: 7, unknown: 0, checkedAt: 50 });
    rememberUnchecked('p', doc('a', 'b'), 70);
    expect(readSummary('p')).toMatchObject({ healthy: 0, down: 0, unknown: 2, checkedAt: null });
  });

  it('takes little room for a large project', () => {
    rememberSummary('p', summarise(doc(...Array.from({ length: 5000 }, (_, i) => `00000000-0000-4000-8000-${String(i).padStart(12, '0')}`)), () => 'down', 100));
    expect(kept.get('corelens.summary.p')!.length).toBeLessThan(60_000);
  });

  it('reads a line from before the time was kept', () => {
    kept.set('corelens.summary.old', JSON.stringify({ devices: 8, links: 7, pages: 1, healthy: 1, warning: 0, down: 7, unknown: 0, at: 50 }));
    kept.set('corelens.summary.zero', JSON.stringify({ devices: 8, links: 7, pages: 1, healthy: 0, warning: 0, down: 0, unknown: 8, at: 50 }));
    expect(readSummary('old')?.checkedAt).toBe(50);
    expect(readSummary('zero')?.checkedAt).toBeNull();
  });
});
