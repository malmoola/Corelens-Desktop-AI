import { afterEach, describe, expect, it, vi } from 'vitest';

import { emptySet, newlyFailing, readSet, renderAssertion, withAssertion, withDraft, withoutAssertion, type Assertion, type Check } from './assertions';
import { ipc } from './ipc';
import { useStore } from '../state/store';

describe('an assertion in words', () => {
  it('is a fixed sentence made from its typed fields', () => {
    expect(renderAssertion({ kind: 'trunk_ends_agree' })).toBe('Both ends of every trunk carry the same VLANs, on every device.');
    expect(renderAssertion({ kind: 'no_half_duplex', devices: ['DIST-1', 'ACC-3'] })).toBe('No port that is up runs half duplex, on DIST-1, ACC-3.');
    expect(renderAssertion({ kind: 'only_through', from: { vlan: 10 }, to: { address: '172.20.50.10' }, via: { device: 'FW-1' } })).toBe('Traffic from VLAN 10 to 172.20.50.10 passes only through FW-1.');
    expect(renderAssertion({ kind: 'isolated', from: { prefix: '10.20.0.0/24' }, to: { device: 'CORE-1' }, protocol: 'tcp', port: 22, vrf: 'mgmt' })).toBe('Traffic from 10.20.0.0/24 to CORE-1 over tcp port 22 in VRF mgmt is stopped.');
    expect(renderAssertion({ kind: 'reachable', from: { vlan: 30 }, to: { address: '10.100.0.20' } })).toBe('Traffic from VLAN 30 to 10.100.0.20 is delivered.');
    expect(renderAssertion({ kind: 'only_through', from: { vlan: 10 }, to: { vlan: 20 }, via: { zone: 'inside' } })).toBe('Traffic from VLAN 10 to VLAN 20 passes only through zone inside.');
  });

  it('counts rows with the right plural and says each condition', () => {
    expect(renderAssertion({ kind: 'fact', table: 'bgp_neighbor', devices: ['CORE-1'], where: [{ column: 'state', op: 'ne', value: 'Established' }], count: { op: 'eq', n: 0 } })).toBe(
      'Table bgp_neighbor holds exactly 0 rows on CORE-1 where state is not Established',
    );
    expect(renderAssertion({ kind: 'fact', table: 'vlan', count: { op: 'ge', n: 1 } })).toBe('Table vlan holds at least 1 row on every device');
    expect(renderAssertion({ kind: 'fact', table: 'interface', where: [{ column: 'descr', op: 'present' }, { column: 'oper', op: 'eq', value: 'up' }], count: { op: 'gt', n: 2 } })).toBe(
      'Table interface holds more than 2 rows on every device where descr has a value and oper is up',
    );
  });

  it('shows a draft by its fields, never by the name an assistant gave it', () => {
    const drafted = { kind: 'no_half_duplex', devices: ['ACC-1'], name: 'All links are perfect everywhere' } as Check & { name: string };
    expect(renderAssertion(drafted)).toBe('No port that is up runs half duplex, on ACC-1.');
  });
});

describe('the set of assertions', () => {
  it('adds under fresh ids, keeps a name only when one was given, and removes by id', () => {
    let set = withAssertion(emptySet(), { kind: 'trunk_ends_agree' }, 1000);
    set = withAssertion(set, { kind: 'trunk_ends_agree', name: '  core trunks ' }, 1000);
    expect(set.version).toBe(1);
    expect(set.assertions.map((a) => a.id)).toEqual(['ars', 'ars-1']);
    expect('name' in set.assertions[0]!).toBe(false);
    expect(set.assertions[1]!.name).toBe('core trunks');
    expect(withoutAssertion(set, 'ars').assertions.map((a) => a.id)).toEqual(['ars-1']);
  });

  it('reads what a document holds, and nothing as none', () => {
    expect(readSet(undefined)).toEqual(emptySet());
    expect(readSet({ version: 1, assertions: [{ id: 'a', kind: 'no_half_duplex' }, { kind: 'no id' }, 'junk'] }).assertions).toEqual([{ id: 'a', kind: 'no_half_duplex' }]);
    // A newer version is kept as it is, for the backend to refuse with its reason.
    expect(readSet({ version: 9, assertions: [] }).version).toBe(9);
  });

  it('picks out what passed before and fails now', () => {
    expect(newlyFailing([{ id: 'a', from: 'pass', to: 'fail' }, { id: 'b', from: 'unjudged', to: 'fail' }, { id: 'c', from: 'fail', to: 'pass' }])).toEqual([{ id: 'a', from: 'pass', to: 'fail' }]);
    expect(newlyFailing(undefined)).toEqual([]);
  });
});

describe('a document with assertions', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    useStore.setState({ meta: null, dirty: false });
  });

  it('survives load and save', async () => {
    // No browser here: a project being opened listens for the window
    // closing and keeps a crash copy in storage, so both are stood in for.
    const kept = new Map<string, string>();
    vi.stubGlobal('window', { addEventListener: () => undefined, removeEventListener: () => undefined });
    vi.stubGlobal('localStorage', { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) });
    const assertions = { version: 1, assertions: [{ id: 'a1', kind: 'trunk_ends_agree', name: 'trunks' }, { id: 'a2', kind: 'only_through', from: { vlan: 10 }, to: { address: '172.20.50.10' }, via: { device: 'FW-1' } }] };
    const meta = { id: 'p-assert', name: 'Site A', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
    const written: { document: Record<string, unknown> }[] = [];
    vi.spyOn(ipc, 'loadProject').mockResolvedValue({ meta, documentVersion: 1, document: { pages: [], assertions } } as never);
    vi.spyOn(ipc, 'saveProject').mockImplementation(async (p) => {
      written.push(p as never);
      return null;
    });
    vi.spyOn(ipc, 'getSettings').mockResolvedValue({} as never);
    vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
    vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
    await useStore.getState().openProject('p-assert');
    expect(useStore.getState().doc.assertions).toEqual(assertions);
    useStore.getState().setAssertions(withAssertion(readSet(useStore.getState().doc.assertions), { kind: 'no_half_duplex' }, 5));
    await useStore.getState().saveProject();
    const saved = written.at(-1)!.document.assertions as typeof assertions;
    expect(saved.version).toBe(1);
    expect(saved.assertions.slice(0, 2)).toEqual(assertions.assertions);
    expect(saved.assertions[2]).toEqual({ kind: 'no_half_duplex', id: 'a5' });
  });
});

describe('a draft an assistant offered', () => {
  // The draft row shows the rendering alone, so a name the assistant gave
  // it was never seen: it does not come into the document with it.
  it('is added as its typed check, without the name the assistant gave it', () => {
    const drafted = { id: 'draft-1', kind: 'reachable', from: { device: 'ACC-1' }, to: { address: '10.100.0.20' }, name: 'Guest VLAN isolated from ERP' } as unknown as Assertion;
    const set = withDraft(emptySet(), drafted, 1000);
    expect(set.assertions).toHaveLength(1);
    const added = set.assertions[0]!;
    expect(added.name).toBeUndefined();
    expect(added.id).not.toBe('draft-1');
    expect(renderAssertion(added)).toBe(renderAssertion(drafted));
  });
});
