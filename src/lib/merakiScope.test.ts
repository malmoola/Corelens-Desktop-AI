import { describe, expect, it } from 'vitest';

import type { MerakiNetwork, MerakiScope } from './ipc';
import { MAX_DIAGNOSE_NETWORKS, merakiRunChoice, scopedIds, scopeOffer, toggled } from './merakiScope';

const scope: MerakiScope = { organizationId: 'O1', organizationName: 'Alpha', networks: [{ id: 'L_1', name: 'Alpha HQ' }] };
const net = (id: string): MerakiNetwork => ({ id, name: id, productTypes: [], tags: [] });

describe('scopeOffer', () => {
  it('asks on the first customer chosen in a project with no scope', () => {
    expect(scopeOffer(null, 'O1', new Set())).toBe('ask');
  });
  it('does not ask again once put aside, nor with nothing chosen', () => {
    expect(scopeOffer(null, 'O1', new Set(['O1']))).toBe('none');
    expect(scopeOffer(null, '', new Set())).toBe('none');
  });
  it('offers the networks of the scope’s own organisation and a change for another', () => {
    expect(scopeOffer(scope, 'O1', new Set())).toBe('networks');
    expect(scopeOffer(scope, 'O2', new Set())).toBe('change');
    expect(scopeOffer(scope, 'O2', new Set(['O2']))).toBe('none');
  });
});

describe('the network ticks', () => {
  it('reads a scope’s networks, none meaning all', () => {
    expect(scopedIds(scope)).toEqual(['L_1']);
    expect(scopedIds({ ...scope, networks: [] })).toEqual([]);
    expect(scopedIds(null)).toEqual([]);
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
