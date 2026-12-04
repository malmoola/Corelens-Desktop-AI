import { describe, expect, it } from 'vitest';
import { readWorkspaces, UNASSIGNED, workspaceOf } from './workspaces';

describe('workspaces as the page reads them', () => {
  it('keep what has the right shape and always have Unassigned', () => {
    const tree = readWorkspaces({
      workspaces: [{ id: 'w1', name: 'Example Corp', createdMs: 5, unassigned: true }, { id: 7, name: 'bad' }, null],
      placement: { p1: 'w1', p2: 3 },
    });
    expect(tree.workspaces.map((w) => w.id)).toEqual([UNASSIGNED, 'w1']);
    expect(tree.workspaces[1]).toEqual({ id: 'w1', name: 'Example Corp', createdMs: 5, unassigned: false });
    expect(tree.placement).toEqual({ p1: 'w1' });
    expect(readWorkspaces(undefined).workspaces.map((w) => w.id)).toEqual([UNASSIGNED]);
  });

  it('put a project whose workspace is gone, or unnamed, in Unassigned', () => {
    const tree = readWorkspaces({ workspaces: [{ id: UNASSIGNED, name: 'Unassigned' }, { id: 'w1', name: 'A' }], placement: { p1: 'w1', p2: 'gone' } });
    expect(workspaceOf(tree, 'p1')).toBe('w1');
    expect(workspaceOf(tree, 'p2')).toBe(UNASSIGNED);
    expect(workspaceOf(tree, 'p3')).toBe(UNASSIGNED);
  });
});
