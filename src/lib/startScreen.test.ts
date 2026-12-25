import { describe, expect, it } from 'vitest';

import { SAMPLES } from './samples';
import { emptyGroupSays, groupByWorkspace, isSeed, mapProjectName, matchesSearch, moveNotes, sampleThumb, workspaceCounts } from './startScreen';
import { readWorkspaces, UNASSIGNED, type Workspace } from './workspaces';
import type { ProjectMeta } from '../types/domain';

const when = new Date(2026, 9, 10, 12);

describe('mapProjectName', () => {
  it('names a project after the seed address\'s /24 and the date', () => {
    expect(mapProjectName('192.0.2.1', when)).toBe('192.0.2.0/24 — 10 Oct 2026');
  });

  it('uses the first of several seeds, and a hostname as it is', () => {
    expect(mapProjectName('198.51.100.7, 198.51.100.9', when)).toBe('198.51.100.0/24 — 10 Oct 2026');
    expect(mapProjectName('core-sw1.example.test', when)).toBe('core-sw1.example.test — 10 Oct 2026');
  });

  it('still has a name with no seed', () => {
    expect(mapProjectName('', when)).toBe('New network — 10 Oct 2026');
  });
});

describe('isSeed', () => {
  it('takes an address or a name', () => {
    expect(isSeed('192.0.2.1')).toBe(true);
    expect(isSeed(' core-sw1.example.test ')).toBe(true);
  });

  it('refuses what is neither', () => {
    expect(isSeed('')).toBe(false);
    expect(isSeed('192.0.2.300')).toBe(false);
    expect(isSeed('two words')).toBe(false);
    expect(isSeed('-bad-')).toBe(false);
  });
});

describe('sampleThumb', () => {
  it('draws every sample from its own devices and links, inside the card', () => {
    for (const s of SAMPLES) {
      const thumb = sampleThumb(s.build());
      expect(thumb.dots.length, s.name).toBeGreaterThan(3);
      expect(thumb.lines.length, s.name).toBeGreaterThan(2);
      for (const d of thumb.dots) {
        expect(d.x).toBeGreaterThanOrEqual(0);
        expect(d.x).toBeLessThanOrEqual(280);
        expect(d.y).toBeGreaterThanOrEqual(0);
        expect(d.y).toBeLessThanOrEqual(120);
      }
    }
  });

  it('gives each device its family', () => {
    const thumb = sampleThumb(SAMPLES[1]!.build());
    expect(new Set(thumb.dots.map((d) => d.family)).size).toBeGreaterThan(1);
  });

  it('is different for different samples', () => {
    const a = JSON.stringify(sampleThumb(SAMPLES[1]!.build()));
    const b = JSON.stringify(sampleThumb(SAMPLES[2]!.build()));
    expect(a).not.toBe(b);
  });
});

describe('projects under their workspaces', () => {
  const meta = (id: string, name: string, extra: Partial<ProjectMeta> = {}): ProjectMeta => ({
    id, name, customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 0, updatedAt: 0, archived: false, ...extra,
  });
  const tree = readWorkspaces({
    workspaces: [
      { id: UNASSIGNED, name: 'Unassigned' },
      { id: 'wa', name: 'Example Corp A' },
      { id: 'wb', name: 'Example Corp B' },
    ],
    placement: { p1: 'wa', p2: UNASSIGNED, p3: 'wa', p4: 'gone' },
  });
  const projects = [meta('p1', 'Core swap'), meta('p2', 'Lab'), meta('p3', 'Branch refresh', { ticket: 'CHG-1' }), meta('p4', 'Orphan')];

  it('groups in the workspaces\' order, keeping each group in the order given', () => {
    const groups = groupByWorkspace(projects, tree);
    expect(groups.map((g) => [g.workspace.id, g.projects.map((p) => p.id)])).toEqual([
      [UNASSIGNED, ['p2', 'p4']],
      ['wa', ['p1', 'p3']],
    ]);
  });

  it('shows an empty workspace only when asked to', () => {
    expect(groupByWorkspace(projects, tree, (w) => w.id === 'wb').map((g) => g.workspace.id)).toEqual([UNASSIGNED, 'wa', 'wb']);
    expect(groupByWorkspace([], tree).length).toBe(0);
  });

  it('counts each workspace\'s projects, a project in a gone workspace under Unassigned', () => {
    expect(workspaceCounts(projects, tree)).toEqual({ [UNASSIGNED]: 2, wa: 2, wb: 0 });
  });

  it('finds a project by its workspace\'s name as well as its own fields', () => {
    expect(matchesSearch(projects[0]!, 'Example Corp A', 'corp a')).toBe(true);
    expect(matchesSearch(projects[0]!, 'Example Corp A', 'corp b')).toBe(false);
    expect(matchesSearch(projects[2]!, 'Example Corp A', 'chg-1')).toBe(true);
    expect(matchesSearch(projects[1]!, 'Unassigned', '')).toBe(true);
  });
});

describe('a workspace with no project of its own in the list', () => {
  const at = { held: 1, below: 0, shelved: 0, archived: false, searching: false };
  it('is called empty only when it holds none', () => {
    expect(emptyGroupSays({ ...at, held: 0 })).toBe('empty');
    expect(emptyGroupSays({ ...at, below: 1 })).toBe('inFolders');
    expect(emptyGroupSays(at)).toBe('elsewhere');
    expect(emptyGroupSays({ ...at, held: 0, shelved: 2 })).toBe('allArchived');
  });
  it('says nothing more under a search that found nothing in it', () => {
    expect(emptyGroupSays({ ...at, searching: true })).toBeNull();
    expect(emptyGroupSays({ ...at, held: 0, searching: true })).toBe('empty');
  });
  it('is about the archived where those are what is listed', () => {
    expect(emptyGroupSays({ ...at, archived: true })).toBe('noneArchived');
  });
});

describe('what moving a project between workspaces says', () => {
  const ws = (id: string): Workspace => ({ id, name: id, createdMs: 0, unassigned: id === UNASSIGNED });
  const un = ws(UNASSIGNED);
  const a = ws('a');
  const b = ws('b');

  it('says logins are left behind and others become reachable', () => {
    expect(moveNotes({ from: a, to: b, fromSettings: {}, toSettings: { aiLocalOnly: '1' }, fromLogins: 2, toLogins: 3, appLocalOnly: false })).toEqual(['leavesLogins', 'sharedLogins']);
    expect(moveNotes({ from: un, to: b, fromSettings: {}, toSettings: { aiLocalOnly: '1' }, fromLogins: 2, toLogins: 3, appLocalOnly: false })).toEqual(['sharedLogins']);
    expect(moveNotes({ from: a, to: un, fromSettings: {}, toSettings: { aiLocalOnly: '1' }, fromLogins: 2, toLogins: 3, appLocalOnly: false })).toEqual(['leavesLogins']);
  });

  it('says nothing of logins a workspace does not keep, or that could not be counted', () => {
    const base = { from: a, to: b, fromSettings: {}, toSettings: { aiLocalOnly: '1' }, appLocalOnly: false };
    expect(moveNotes({ ...base, fromLogins: 0, toLogins: 0 })).toEqual([]);
    expect(moveNotes({ ...base, fromLogins: 2, toLogins: 0 })).toEqual(['leavesLogins']);
    expect(moveNotes({ ...base, fromLogins: 0, toLogins: 1 })).toEqual(['sharedLogins']);
    expect(moveNotes({ ...base, fromLogins: null, toLogins: null })).toEqual([]);
  });

  it('says the bridge is allowed there', () => {
    expect(moveNotes({ from: un, to: b, fromSettings: {}, toSettings: { aiLocalOnly: '1', mcpAllowed: '1' }, fromLogins: 2, toLogins: 3, appLocalOnly: false })).toContain('bridgeAllowed');
  });

  it('says local only is off there, and that it was on where it came from', () => {
    expect(moveNotes({ from: un, to: b, fromSettings: {}, toSettings: {}, fromLogins: 2, toLogins: 3, appLocalOnly: false })).toEqual(['sharedLogins', 'notLocalOnly']);
    expect(moveNotes({ from: a, to: b, fromSettings: { aiLocalOnly: '1' }, toSettings: {}, fromLogins: 2, toLogins: 3, appLocalOnly: false })).toEqual(['leavesLogins', 'sharedLogins', 'notLocalOnly', 'leavesLocalOnly']);
  });

  it('says this computer\'s local only still holds when it is on', () => {
    expect(moveNotes({ from: a, to: b, fromSettings: { aiLocalOnly: '1' }, toSettings: {}, fromLogins: 2, toLogins: 3, appLocalOnly: true })).toEqual(['leavesLogins', 'sharedLogins', 'appLocalOnly']);
  });

  it('says nothing about settings it could not read', () => {
    expect(moveNotes({ from: un, to: b, fromSettings: null, toSettings: null, fromLogins: 2, toLogins: 3, appLocalOnly: false })).toEqual(['sharedLogins', 'settingsUnknown']);
  });
});
