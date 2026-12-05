import { describe, expect, it } from 'vitest';

import type { HealthStatus } from '../types/domain';
import { buildTree, flattenTree, LEAF_WINDOW, leafWindow, openForFit, pathTo, type TreeLeafRow } from './objectTree';

const leaf = (id: string, site: string, role: TreeLeafRow['role'], status: HealthStatus = 'healthy'): TreeLeafRow & { name: string } => ({
  id, kind: role === 'links' ? 'link' : 'node', status, site, role, name: id,
});

const estate = () => [
  leaf('core', 'HQ', 'core'),
  leaf('d1', 'HQ', 'distribution', 'warning'),
  leaf('a1', 'HQ', 'access'),
  leaf('a2', 'HQ', 'access', 'down'),
  leaf('l1', 'HQ', 'links'),
  leaf('r1', 'Branch', 'edge'),
  leaf('b1', 'Branch', 'access'),
  leaf('b2', 'Branch', 'access'),
  leaf('x1', '', 'other'),
];

describe('buildTree', () => {
  it('groups by site, then by role in tier order, with links last', () => {
    const tree = buildTree(estate(), (s) => s || 'No site');
    expect(tree.map((b) => b.label)).toEqual(['Branch', 'HQ', 'No site']);
    const hq = tree[1]!;
    expect(hq.children.map((b) => b.label)).toEqual(['Core', 'Distribution', 'Access', 'Links']);
    expect(hq.count).toBe(5);
    expect(hq.worst).toBe('down');
    expect(hq.down).toBe(1);
    expect(hq.warning).toBe(1);
  });

  it('skips the site level when there is only one site', () => {
    const rows = estate().filter((r) => r.site === 'HQ');
    const tree = buildTree(rows, (s) => s);
    expect(tree.map((b) => b.label)).toEqual(['Core', 'Distribution', 'Access', 'Links']);
    expect(tree.every((b) => b.depth === 0 && b.children.length === 0)).toBe(true);
  });

  it('is flat — no branches — when there is one site and one role', () => {
    expect(buildTree([leaf('a', '', 'access'), leaf('b', '', 'access')], (s) => s)).toEqual([]);
  });
});

describe('flattenTree and pathTo', () => {
  it('draws a branch, then what is under it while it is open', () => {
    const tree = buildTree(estate(), (s) => s || 'No site');
    const hqKey = tree[1]!.key;
    const accessKey = tree[1]!.children[2]!.key;
    const drawn = flattenTree(tree, new Set([hqKey, accessKey]));
    const text = drawn.map((r) => (r.kind === 'branch' ? `[${r.branch.label}${r.open ? '-' : '+'}]` : r.row.id));
    expect(text).toEqual(['[Branch+]', '[HQ-]', '[Core+]', '[Distribution+]', '[Access-]', 'a1', 'a2', '[Links+]', '[No site+]']);
    expect(pathTo(tree, 'a2')).toEqual([hqKey, accessKey]);
    expect(pathTo(tree, 'nobody')).toEqual([]);
  });
});

describe('openForFit', () => {
  const tree = () => buildTree(estate(), (s) => s || 'No site');

  it('opens everything when it fits', () => {
    const open = openForFit(tree(), 100, null, new Map());
    expect(flattenTree(tree(), open).filter((r) => r.kind === 'leaf').length).toBe(9);
  });

  it('folds the devices under their roles when the rows would not fit', () => {
    // 3 sites + 7 role branches + 9 leaves = 19 rows; 14 fit.
    const open = openForFit(tree(), 14, null, new Map());
    const drawn = flattenTree(tree(), open);
    expect(drawn.length).toBeLessThanOrEqual(14);
    expect(drawn.filter((r) => r.kind === 'leaf').length).toBe(0);
    expect(drawn.filter((r) => r.kind === 'branch' && r.branch.depth === 1).length).toBe(7);
  });

  it('keeps the branch holding the selection open whatever fits', () => {
    const open = openForFit(tree(), 5, 'a2', new Map());
    const drawn = flattenTree(tree(), open);
    expect(drawn.some((r) => r.kind === 'leaf' && r.row.id === 'a2')).toBe(true);
    // And only that site is open.
    expect(drawn.filter((r) => r.kind === 'branch' && r.branch.depth === 0 && r.open).map((r) => (r as { branch: { label: string } }).branch.label)).toEqual(['HQ']);
  });

  it('leaves what somebody opened or closed by hand as they left it', () => {
    const t = tree();
    const branchKey = t[0]!.key;
    const hqAccess = t[1]!.children[2]!.key;
    const open = openForFit(t, 100, null, new Map([[hqAccess, false], [branchKey, false]]));
    expect(open.has(hqAccess)).toBe(false);
    expect(open.has(branchKey)).toBe(false);
    const tight = openForFit(t, 5, null, new Map([[hqAccess, true]]));
    expect(tight.has(hqAccess)).toBe(true);
  });
});

describe('leafWindow', () => {
  it('draws a short branch whole', () => {
    expect(leafWindow(40, -1, undefined)).toEqual({ start: 0, end: 40 });
    expect(leafWindow(40, 39, undefined)).toEqual({ start: 0, end: 40 });
  });

  it('draws the first rows of a long branch when nothing in it is selected', () => {
    expect(leafWindow(500, -1, undefined)).toEqual({ start: 0, end: LEAF_WINDOW });
  });

  it('puts the window around the selected row, inside the branch', () => {
    expect(leafWindow(500, 250, undefined)).toEqual({ start: 200, end: 300 });
    expect(leafWindow(500, 10, undefined)).toEqual({ start: 0, end: 100 });
    expect(leafWindow(500, 499, undefined)).toEqual({ start: 400, end: 500 });
  });

  it('keeps what was chosen while it holds the selection, and moves to the selection when it does not', () => {
    expect(leafWindow(500, -1, { start: 0, end: 300 })).toEqual({ start: 0, end: 300 });
    expect(leafWindow(500, 120, { start: 0, end: 300 })).toEqual({ start: 0, end: 300 });
    expect(leafWindow(500, 450, { start: 0, end: 300 })).toEqual({ start: 400, end: 500 });
  });

  it('clamps a chosen window to rows that are still there', () => {
    expect(leafWindow(150, -1, { start: 100, end: 300 })).toEqual({ start: 100, end: 150 });
    expect(leafWindow(50, -1, { start: 100, end: 300 })).toEqual({ start: 0, end: 50 });
  });
});
