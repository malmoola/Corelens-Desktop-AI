import { describe, expect, it } from 'vitest';
import { findOnDiagram, samePort } from './onDiagram';
import type { ProjectPage } from '../state/store';

const device = (id: string, label: string, address?: string, hostname?: string) => ({
  id, type: 'device', position: { x: 0, y: 0 },
  data: { label, hostname, deviceType: 'switch', tags: [], addresses: address ? [{ id: `${id}-a`, label: 'Mgmt', address, isPrimary: true }] : [] },
});
const link = (id: string, source: string, target: string, sourcePortLabel: string, targetPortLabel: string) => ({
  id, source, target, data: { sourcePortLabel, targetPortLabel, label: '' },
});
const page = (id: string, nodes: unknown[], edges: unknown[] = []) => ({ id, name: id, nodes, edges, canvas: {} }) as unknown as ProjectPage;

const pages = [
  page('p1', [device('a', 'CORE-1', '192.0.2.1'), device('b', 'Access 1', '192.0.2.11', 'ACC-1')], [link('ab', 'a', 'b', 'GigabitEthernet1/0/24', 'Gi1/0/1')]),
  page('p2', [device('c', 'DIST-1', '192.0.2.5'), device('d', 'ACC-1 copy', undefined, 'acc-1')], [link('cd', 'c', 'd', 'Po11 (Gi1/0/1, Gi1/0/2)', 'Po1')]),
];

describe('samePort', () => {
  it('matches a long and a short name for one port, in any case', () => {
    expect(samePort('Gi1/0/1', 'GigabitEthernet1/0/1')).toBe(true);
    expect(samePort('gi1/0/1', 'Gi1/0/1')).toBe(true);
    expect(samePort('Gi1/0/10', 'Gi1/0/1')).toBe(false);
  });
  it('matches one port of a bundle label', () => {
    expect(samePort('Po11 (Gi1/0/1, Gi1/0/2)', 'GigabitEthernet1/0/2')).toBe(true);
    expect(samePort('Po11 (Gi1/0/1, Gi1/0/2)', 'Port-channel11')).toBe(true);
  });
  it('matches nothing to an empty port', () => {
    expect(samePort('Gi1/0/1', '  ')).toBe(false);
    expect(samePort(undefined, 'Gi1/0/1')).toBe(false);
  });
});

describe('findOnDiagram', () => {
  it('finds a device by its host name or label, on the page in front first', () => {
    expect(findOnDiagram(pages, 'p1', { name: 'acc-1' })).toMatchObject({ pageId: 'p1', nodeId: 'b', edgeId: null });
    expect(findOnDiagram(pages, 'p2', { name: 'ACC-1' })).toMatchObject({ pageId: 'p2', nodeId: 'd' });
    expect(findOnDiagram(pages, 'p1', { name: 'core-1' })).toMatchObject({ nodeId: 'a' });
  });

  it('finds a device on another page, and by address', () => {
    expect(findOnDiagram(pages, 'p1', { name: 'DIST-1' })).toMatchObject({ pageId: 'p2', nodeId: 'c' });
    expect(findOnDiagram(pages, 'p1', { name: 'not drawn', address: '192.0.2.5' })).toMatchObject({ pageId: 'p2', nodeId: 'c' });
  });

  it('names the link on the asked port, on either end', () => {
    expect(findOnDiagram(pages, 'p1', { name: 'ACC-1' }, 'GigabitEthernet1/0/1')).toMatchObject({ nodeId: 'b', edgeId: 'ab' });
    expect(findOnDiagram(pages, 'p1', { name: 'CORE-1' }, 'Gi1/0/24')).toMatchObject({ nodeId: 'a', edgeId: 'ab' });
    expect(findOnDiagram(pages, 'p1', { name: 'DIST-1' }, 'Gi1/0/2')).toMatchObject({ nodeId: 'c', edgeId: 'cd' });
  });

  it('gives the device without a link when the port is not drawn', () => {
    expect(findOnDiagram(pages, 'p1', { name: 'CORE-1' }, 'Gi1/0/9')).toMatchObject({ nodeId: 'a', edgeId: null });
  });

  it('gives nothing for a device nobody drew, or for nothing asked', () => {
    expect(findOnDiagram(pages, 'p1', { name: 'PRINTER-2F', address: '192.0.2.60' })).toBeNull();
    expect(findOnDiagram(pages, 'p1', { name: '', address: null })).toBeNull();
  });
});
