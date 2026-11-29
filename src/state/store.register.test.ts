/**
 * The register keeps each routing table apart.
 *
 * Two routing tables may hold the same address and the same subnet: that is
 * what a second table is for. A subnet could be added to each, and then an
 * address could not, because the check for "already in the register" asked
 * of the address alone; and the Global subnet of the pair could not be
 * renamed, because its own CIDR was found in the other table.
 */
import { beforeEach, describe, expect, it } from 'vitest';

import { useStore } from './store';

beforeEach(() => {
  useStore.setState((st) => ({ doc: { ...st.doc, ipam: {} }, past: [], future: [], dirty: false }));
});

const ipam = () => useStore.getState().doc.ipam!;

describe('one address in two routing tables', () => {
  it('is two entries, and one table still refuses its own twice', () => {
    const s = useStore.getState();
    expect(s.addIpamVrf({ name: 'Lab' })).toBeNull();
    const lab = ipam().vrfs![0]!.id;
    expect(s.addIpamEntry({ address: '192.0.2.10', label: 'a', kind: 'in-use' })).toBeNull();
    expect(useStore.getState().addIpamEntry({ address: '192.0.2.10', label: 'b', kind: 'in-use', vrfId: lab })).toBeNull();
    expect(ipam().entries).toHaveLength(2);
    // The same address again, in each table it is already in.
    expect(useStore.getState().addIpamEntry({ address: '192.0.2.10', label: 'c', kind: 'in-use' })).toMatch(/already in the register/);
    expect(useStore.getState().addIpamEntry({ address: '192.0.2.10', label: 'd', kind: 'in-use', vrfId: lab })).toMatch(/already in the register/);
  });

  it('can each be edited, and one cannot be moved onto the other', () => {
    useStore.getState().addIpamVrf({ name: 'Lab' });
    const lab = ipam().vrfs![0]!.id;
    useStore.getState().addIpamEntry({ address: '192.0.2.10', label: 'a', kind: 'in-use' });
    useStore.getState().addIpamEntry({ address: '192.0.2.10', label: 'b', kind: 'in-use', vrfId: lab });
    useStore.getState().addIpamEntry({ address: '192.0.2.11', label: 'c', kind: 'in-use', vrfId: lab });
    const [global, inLab, other] = ipam().entries!;
    expect(useStore.getState().updateIpamEntry(global!.id, { label: 'renamed' })).toBeNull();
    expect(useStore.getState().updateIpamEntry(inLab!.id, { label: 'renamed too' })).toBeNull();
    expect(useStore.getState().updateIpamEntry(other!.id, { address: '192.0.2.10' })).toMatch(/already in the register/);
  });
});

describe('one subnet in two routing tables', () => {
  it('can be renamed in either', () => {
    useStore.getState().addIpamVrf({ name: 'Lab' });
    const lab = ipam().vrfs![0]!.id;
    expect(useStore.getState().addIpamSubnet('192.0.2.0/24')).toBeNull();
    expect(useStore.getState().addIpamSubnet('192.0.2.0/24', { vrfId: lab })).toBeNull();
    const [global, inLab] = ipam().subnets!;
    expect(useStore.getState().updateIpamSubnet(global!.id, { cidr: '192.0.2.0/24', name: 'Users' })).toBeNull();
    expect(useStore.getState().updateIpamSubnet(inLab!.id, { cidr: '192.0.2.0/24', name: 'Lab users' })).toBeNull();
    expect(ipam().subnets!.map((x) => x.name)).toEqual(['Users', 'Lab users']);
  });
});

describe('many addresses added at once', () => {
  // An import added each address as a change of its own: a step of undo
  // and a line of history for every one of them.
  it('are one undo step and one line of history', () => {
    const before = useStore.getState().past.length;
    const said = useStore.getState().addIpamEntries(
      [
        { address: '192.0.2.10', label: 'a', kind: 'in-use' },
        { address: '192.0.2.11', label: 'b', kind: 'in-use' },
        { address: '192.0.2.12', label: 'c', kind: 'reserved' },
      ],
      'Import addresses',
    );
    expect(said).toEqual({ added: 3, refused: 0 });
    expect(useStore.getState().past.length).toBe(before + 1);
    expect(ipam().audit).toHaveLength(1);
    expect(ipam().audit![0]).toMatchObject({ action: 'added', object: 'address', label: '3 addresses' });
    useStore.getState().undo();
    expect(useStore.getState().doc.ipam?.entries ?? []).toHaveLength(0);
  });

  it('count what cannot be added, and add the rest', () => {
    useStore.getState().addIpamEntry({ address: '192.0.2.10', label: 'held', kind: 'in-use' });
    const said = useStore.getState().addIpamEntries(
      [
        { address: '192.0.2.10', label: 'again', kind: 'in-use' },
        { address: 'not an address', label: 'x', kind: 'in-use' },
        { address: '192.0.2.11', label: 'new', kind: 'in-use' },
        { address: '192.0.2.11', label: 'twice in one list', kind: 'in-use' },
      ],
      'Import addresses',
    );
    expect(said).toEqual({ added: 1, refused: 3 });
    // Nothing to add is nothing to undo.
    const steps = useStore.getState().past.length;
    expect(useStore.getState().addIpamEntries([{ address: '192.0.2.10', label: 'again', kind: 'in-use' }], 'Import addresses')).toEqual({ added: 0, refused: 1 });
    expect(useStore.getState().past.length).toBe(steps);
  });
});
