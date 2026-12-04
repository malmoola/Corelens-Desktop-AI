import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { readWorkspaces, readWorkspaceSettings, UNASSIGNED, WORKSPACE_KEYS, workspaceOf, workspacePrivacy, workspaceSign, onPrivacyChanged, privacyChanged } from './workspaces';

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

describe('a workspace\'s settings as the page reads them', () => {
  it('keep only the tier\'s own keys, as text', () => {
    expect(readWorkspaceSettings({ aiLocalOnly: '1', mcpAllowed: 1, aiLibraryFolder: '', aiProvider: 'anthropic' })).toEqual({ aiLocalOnly: '1' });
    expect(readWorkspaceSettings(null)).toEqual({});
    expect(readWorkspaceSettings(['aiLocalOnly'])).toEqual({});
  });

  it('name the keys the backend accepts, no more and no fewer', () => {
    const rust = readFileSync('src-tauri/src/workspace_settings.rs', 'utf8');
    const consts = Object.fromEntries([...rust.matchAll(/pub const (\w+): &str = "(\w+)";/g)].map((m) => [m[1], m[2]]));
    const list = /pub const WORKSPACE_KEYS: \[&str; \d+\] = \[([^\]]*)\]/.exec(rust)?.[1] ?? '';
    const keys = list.split(',').map((s) => s.trim()).filter(Boolean).map((name) => consts[name]);
    expect([...keys].sort()).toEqual([...WORKSPACE_KEYS].sort());
  });
});

describe('workspacePrivacy', () => {
  it('holds local only where either switch is on, and says whose', () => {
    expect(workspacePrivacy(false, {})).toEqual({ localOnly: false, localOnlyBy: 'none', assistantsIn: false });
    expect(workspacePrivacy(false, { aiLocalOnly: '1' }).localOnlyBy).toBe('workspace');
    expect(workspacePrivacy(true, { aiLocalOnly: '1' }).localOnlyBy).toBe('app');
  });
  it('lets assistants in only where allowed and not local only', () => {
    expect(workspacePrivacy(false, { mcpAllowed: '1' }).assistantsIn).toBe(true);
    expect(workspacePrivacy(true, { mcpAllowed: '1' }).assistantsIn).toBe(false);
    expect(workspacePrivacy(false, { mcpAllowed: '1', aiLocalOnly: '1' }).assistantsIn).toBe(false);
  });
});

describe('workspaceSign', () => {
  it('says local only first, whichever switch holds it', () => {
    expect(workspaceSign(workspacePrivacy(true, { mcpAllowed: '1' }))).toEqual({ state: 'localOnly', by: 'app' });
    expect(workspaceSign(workspacePrivacy(false, { aiLocalOnly: '1', mcpAllowed: '1' }))).toEqual({ state: 'localOnly', by: 'workspace' });
  });
  it('says assistants are allowed only where the workspace lets them in and local only is off', () => {
    expect(workspaceSign(workspacePrivacy(false, { mcpAllowed: '1' }))).toEqual({ state: 'assistantsAllowed', by: 'none' });
  });
  it('says assistants are kept out where neither holds', () => {
    expect(workspaceSign(workspacePrivacy(false, {}))).toEqual({ state: 'assistantsOut', by: 'none' });
  });
});

describe('privacyChanged', () => {
  it('tells every listener that a switch moved, until it stops listening', () => {
    let n = 0;
    const stop = onPrivacyChanged(() => {
      n += 1;
    });
    privacyChanged();
    privacyChanged();
    expect(n).toBe(2);
    stop();
    privacyChanged();
    expect(n).toBe(2);
  });
});
