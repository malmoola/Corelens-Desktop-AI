import { describe, expect, it } from 'vitest';

import { anySelected, distinctLinks, sameLinks } from './sameLinks';

const link = (id: string, source: string, target: string, data: Record<string, unknown> = {}) => ({ id, source, target, data });

describe('links that are one cable written more than once', () => {
  it('are the links after the first between the same two ports', () => {
    const edges = [
      link('a', 'sw', 'fw', { sourcePortLabel: 'Port 8', targetPortLabel: 'internal2' }),
      link('b', 'sw', 'fw', { sourcePortLabel: 'Port 8', targetPortLabel: 'internal2' }),
      link('c', 'sw', 'fw', { sourcePortLabel: ' Port 8 ', targetPortLabel: 'internal2' }),
      link('other', 'sw', 'fw', { sourcePortLabel: 'Port 9', targetPortLabel: 'internal3' }),
    ];
    expect([...sameLinks(edges)]).toEqual([['b', { lead: 'a', flipped: false }], ['c', { lead: 'a', flipped: false }]]);
    expect(distinctLinks(edges).map((e) => e.id)).toEqual(['a', 'other']);
  });

  it('whichever way round each was written', () => {
    const edges = [
      link('a', 'sw', 'fw', { sourcePortLabel: 'Port 8', targetPortLabel: 'internal2' }),
      link('back', 'fw', 'sw', { sourcePortLabel: 'internal2', targetPortLabel: 'Port 8' }),
      // The same two names on the other device each: another cable.
      link('crossed', 'fw', 'sw', { sourcePortLabel: 'Port 8', targetPortLabel: 'internal2' }),
    ];
    expect([...sameLinks(edges)]).toEqual([['back', { lead: 'a', flipped: true }]]);
  });

  it('with a port named at one end only, as on a device that was never logged into', () => {
    const edges = [link('a', 'sw', 'host', { sourcePortLabel: 'Gi0/3' }), link('b', 'sw', 'host', { sourcePortLabel: 'Gi0/3', targetPortLabel: '' })];
    expect(sameLinks(edges).get('b')).toEqual({ lead: 'a', flipped: false });
  });

  it('but never links that name no port, which are as many cables as there are links', () => {
    const edges = [link('a', 'r1', 'r2'), link('b', 'r1', 'r2'), link('c', 'r1', 'r2', { sourcePortLabel: '', targetPortLabel: ' ' })];
    expect(sameLinks(edges).size).toBe(0);
    expect(distinctLinks(edges)).toHaveLength(3);
  });

  it('nor a link placed by hand, one of another kind or drawn another way, a leader, or a link from a device to itself', () => {
    const ports = { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi0/2' };
    const edges = [
      link('a', 'r1', 'r2', ports),
      link('anchored', 'r1', 'r2', { ...ports, sourceAnchor: { x: 0.5, y: 1 } }),
      link('bent', 'r1', 'r2', { ...ports, waypoints: [{ x: 10, y: 10 }] }),
      link('pinned', 'r1', 'r2', { ...ports, pinnedSides: true }),
      link('tunnel', 'r1', 'r2', { ...ports, overlay: true }),
      link('straight', 'r1', 'r2', { ...ports, pathType: 'straight' }),
      link('note', 'r1', 'r2', { ...ports, kind: 'leader' }),
      link('loop1', 'r1', 'r1', ports),
      link('loop2', 'r1', 'r1', ports),
    ];
    expect(sameLinks(edges).size).toBe(0);
  });
});

describe('whether a line is drawn selected for a link it stands for', () => {
  const cable = { sourcePortLabel: 'Port 8', targetPortLabel: 'internal2' };
  const page = (chosen: string[]) => [
    { ...link('a', 'sw', 'fw', cable), selected: chosen.includes('a') },
    { ...link('b', 'sw', 'fw', cable), selected: chosen.includes('b') },
    { ...link('c', 'sw', 'fw', cable), selected: chosen.includes('c') },
    { ...link('other', 'sw', 'fw', { sourcePortLabel: 'Port 9' }), selected: chosen.includes('other') },
  ];

  it('is so when any of them is part of the selection', () => {
    expect(anySelected(page(['c']), ['b', 'c'], null)).toBe(true);
    expect(anySelected(page(['b', 'other']), ['b', 'c'], null)).toBe(true);
  });

  it('or is the one link whose details are shown', () => {
    expect(anySelected(page([]), ['b', 'c'], 'c')).toBe(true);
  });

  it('and not for another link, or with nothing selected', () => {
    expect(anySelected(page(['other']), ['b', 'c'], 'other')).toBe(false);
    expect(anySelected(page([]), ['b', 'c'], null)).toBe(false);
    expect(anySelected(page(['a', 'b', 'c']), [], 'a')).toBe(false);
  });

  it('follows the page as its selection changes', () => {
    const before = page(['b']);
    expect(anySelected(before, ['b', 'c'], null)).toBe(true);
    expect(anySelected(before, ['b', 'c'], null)).toBe(true);
    expect(anySelected(page([]), ['b', 'c'], null)).toBe(false);
  });
});
