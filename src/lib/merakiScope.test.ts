import { describe, expect, it } from 'vitest';

import type { MerakiNetwork, MerakiScope } from './ipc';
import { choicesOf, scopeOrNone, MAX_DIAGNOSE_NETWORKS, merakiRunChoice, scopedIds, scopeNames, scopeOrganization, toggled, withNetworks, withoutOrganization } from './merakiScope';

const scope: MerakiScope = {
  organizations: [
    { organizationId: 'O1', organizationName: 'Alpha', networks: [{ id: 'L_1', name: 'Alpha HQ' }] },
    { organizationId: 'O2', organizationName: 'Beta', networks: [] },
  ],
};
const net = (id: string): MerakiNetwork => ({ id, name: id, productTypes: [], tags: [] });

describe('a project’s organisations', () => {
  it('finds one by id and names them all', () => {
    expect(scopeOrganization(scope, 'O2')?.organizationName).toBe('Beta');
    expect(scopeOrganization(scope, 'O3')).toBeNull();
    expect(scopeOrganization(null, 'O1')).toBeNull();
    expect(scopeNames(scope)).toBe('Alpha, Beta');
  });
  it('is sent back as each organisation with its ticked networks', () => {
    expect(choicesOf(scope)).toEqual([
      { organizationId: 'O1', networkIds: ['L_1'] },
      { organizationId: 'O2', networkIds: [] },
    ]);
    expect(choicesOf(null)).toEqual([]);
  });
  it('ticks one organisation’s networks anew, adding it when it is not in yet', () => {
    expect(withNetworks(scope, 'O2', ['L_9'])).toEqual([
      { organizationId: 'O1', networkIds: ['L_1'] },
      { organizationId: 'O2', networkIds: ['L_9'] },
    ]);
    expect(withNetworks(null, 'O3', [])).toEqual([{ organizationId: 'O3', networkIds: [] }]);
  });
  it('removes one and keeps the rest', () => {
    expect(withoutOrganization(scope, 'O1')).toEqual([{ organizationId: 'O2', networkIds: [] }]);
  });
});

describe('the network ticks', () => {
  it('reads an organisation’s networks, none meaning all', () => {
    expect(scopedIds(scope, 'O1')).toEqual(['L_1']);
    expect(scopedIds(scope, 'O2')).toEqual([]);
    expect(scopedIds(null, 'O1')).toEqual([]);
  });
  it('turns one on and off', () => {
    expect(toggled(['a'], 'b')).toEqual(['a', 'b']);
    expect(toggled(['a', 'b'], 'a')).toEqual(['b']);
  });
});

describe('merakiRunChoice', () => {
  const available = [net('L_1'), net('L_2'), net('L_3')];
  it('runs on the ticked networks still in scope, in the list’s order', () => {
    expect(merakiRunChoice(['L_3', 'L_1', 'L_9'], available)).toEqual({ ids: ['L_1', 'L_3'], canRun: true, tooMany: false });
  });
  it('needs at least one, and no more than Rust allows', () => {
    expect(merakiRunChoice([], available).canRun).toBe(false);
    expect(merakiRunChoice(['L_9'], available).canRun).toBe(false);
    const many = Array.from({ length: MAX_DIAGNOSE_NETWORKS + 1 }, (_, i) => net(`L_${i}`));
    const choice = merakiRunChoice(many.map((n) => n.id), many);
    expect(choice.canRun).toBe(false);
    expect(choice.tooMany).toBe(true);
  });
});

describe('a scope without its organisations', () => {
  it('reads as no scope rather than throwing', () => {
    const odd = {} as unknown as MerakiScope;
    expect(scopeOrganization(odd, 'o1')).toBeNull();
    expect(scopedIds(odd, 'o1')).toEqual([]);
    expect(choicesOf(odd)).toEqual([]);
    expect(scopeNames(odd)).toBe('');
    expect(scopeOrNone(odd)).toBeNull();
    expect(scopeOrNone(undefined)).toBeNull();
  });
});
