import { describe, expect, it } from 'vitest';

import { diagramLegend, legendLabel } from './diagramLegend';
import type { TopoEdge, TopoNode } from '../state/store';
import type { HealthStatus } from '../types/domain';

const dev = (id: string, deviceType: string, label = id): TopoNode =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, data: { label, deviceType, tags: [], addresses: [] } }) as unknown as TopoNode;
const edge = (id: string, source: string, target: string, over: Record<string, unknown> = {}): TopoEdge =>
  ({ id, source, target, data: { sourcePortLabel: '', targetPortLabel: '', label: '', ...over } }) as unknown as TopoEdge;

const nodes = [dev('fw', 'firewall'), dev('rt', 'router'), dev('sw1', 'access-switch'), dev('sw2', 'access-switch'), dev('srv', 'server')];
const up = (): HealthStatus => 'healthy';
const keys = (entries: ReturnType<typeof diagramLegend>) => entries.map((e) => `${e.key}:${e.count}`);

describe('the diagram legend in Blueprint Classic', () => {
  const bp = { theme: 'blueprint-classic' as const, linkStatus: up };

  it('lists only the roles the links on the page have, with how many', () => {
    const entries = diagramLegend(nodes, [edge('u', 'fw', 'rt'), edge('t', 'fw', 'sw1'), edge('f', 'sw1', 'sw2'), edge('f2', 'sw2', 'sw1')], bp);
    expect(keys(entries)).toEqual(['fabric:2', 'untrust:1', 'trust:1']);
  });

  it('says nothing of a role, a bolt or a boundary the drawing does not have', () => {
    const entries = diagramLegend(nodes, [edge('a', 'sw1', 'srv')], bp);
    expect(keys(entries)).toEqual(['access:1']);
  });

  it('counts a carrier circuit, a link that is down, and the boundaries drawn', () => {
    const zone = { ...dev('dc', 'zone'), width: 400, height: 300 } as TopoNode;
    const entries = diagramLegend([...nodes, zone], [edge('w', 'rt', 'sw1', { cableType: 'wan' }), edge('d', 'sw1', 'sw2')], {
      theme: 'blueprint-classic',
      linkStatus: (id) => (id === 'd' ? 'down' : 'healthy'),
    });
    expect(keys(entries)).toEqual(['fabric:1', 'boundary:1', 'wan:1', 'down:1']);
  });

  it('takes a role given by hand over the one the ends imply', () => {
    expect(keys(diagramLegend(nodes, [edge('f', 'sw1', 'sw2', { drawingRole: 'untrust' })], bp))).toEqual(['untrust:1']);
    expect(keys(diagramLegend(nodes, [edge('f', 'sw1', 'sw2', { drawingRole: 'wan' })], bp))).toEqual(['fabric:1', 'wan:1']);
  });

  it('keeps a drawn link no device reports as its own entry, and leaves out a colour chosen by hand and a leader', () => {
    const entries = diagramLegend(nodes, [
      edge('n', 'sw1', 'sw2', { drawnCheck: 'unmet' }),
      edge('c', 'sw1', 'sw2', { colorMode: 'fixed', color: '#123456' }),
      edge('l', 'sw1', 'sw2', { kind: 'leader' }),
    ], bp);
    expect(keys(entries)).toEqual(['unmet:1']);
  });

  it('leaves out management links while they are hidden', () => {
    const mgmt = edge('m', 'sw1', 'sw2', { linkKind: 'management' });
    expect(keys(diagramLegend(nodes, [mgmt], bp))).toEqual(['fabric:1']);
    expect(keys(diagramLegend(nodes, [mgmt], { ...bp, hideManagement: true }))).toEqual([]);
  });

  it('leaves out logical links while they are hidden', () => {
    const links = [edge('l3', 'sw1', 'sw2', { layer3: true }), edge('c', 'sw1', 'sw2'), edge('n', 'sw1', 'sw2', { drawnCheck: 'unmet' })];
    expect(keys(diagramLegend(nodes, links, bp))).toEqual(['fabric:2', 'unmet:1']);
    expect(keys(diagramLegend(nodes, links, { ...bp, hideLogical: true }))).toEqual(['fabric:1']);
  });
});

describe('the diagram legend in the standard theme', () => {
  it('lists what the links were found to be made of, and nothing for links never checked', () => {
    const entries = diagramLegend(nodes, [
      edge('e', 'sw1', 'sw2', { drawnCheck: 'met', media: 'ethernet' }),
      edge('s', 'sw1', 'sw2', { drawnCheck: 'met', media: 'sfp' }),
      edge('s2', 'sw1', 'sw2', { drawnCheck: 'met', media: 'sfp' }),
      edge('n', 'sw1', 'sw2', { drawnCheck: 'unmet' }),
      edge('plain', 'sw1', 'sw2'),
    ], { theme: 'standard', linkStatus: up });
    expect(keys(entries)).toEqual(['ethernet:1', 'sfp:2', 'unmet:1']);
    expect(entries.map(legendLabel)).toEqual(['Ethernet (copper)', 'SFP', 'Logical: no cable found']);
    expect(diagramLegend(nodes, [edge('plain', 'sw1', 'sw2')], { theme: 'standard', linkStatus: up })).toEqual([]);
  });

  it('draws no role entries', () => {
    expect(diagramLegend(nodes, [edge('u', 'fw', 'rt')], { theme: 'standard', linkStatus: () => 'down' })).toEqual([]);
  });
});
