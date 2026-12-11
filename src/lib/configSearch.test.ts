import { describe, expect, it } from 'vitest';

import { folderName, nodesForBackupDevices, searchSummary } from './configSearch';
import type { ConfigSearchResult } from './ipc';
import type { ProjectDocument, TopoNode } from '../state/store';

const node = (id: string, label: string, address?: string): TopoNode =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label, addresses: address ? [{ address, isPrimary: true }] : [] } }) as unknown as TopoNode;

const doc = (pages: { id: string; nodes: TopoNode[] }[], active: string) =>
  ({ pages: pages.map((p) => ({ ...p, name: p.id, edges: [] })), activePageId: active }) as unknown as ProjectDocument;

describe('folderName', () => {
  it('makes the folder a device is filed under, as the backup writer does', () => {
    expect(folderName('EXAMPLE-SW-A')).toBe('EXAMPLE-SW-A');
    expect(folderName('  Core switch #1 ')).toBe('Core-switch-1');
    expect(folderName('..hidden..')).toBe('hidden');
    expect(folderName('***')).toBe('');
  });
});

describe('nodesForBackupDevices', () => {
  const pageA = { id: 'a', nodes: [node('n1', 'EXAMPLE-SW-A', '192.0.2.11'), node('n2', 'Drawn otherwise', '192.0.2.12'), node('n3', 'Unrelated', '192.0.2.99')] };
  const pageB = { id: 'b', nodes: [node('n4', 'Core switch 1', '192.0.2.13'), node('n5', 'EXAMPLE-SW-A', '192.0.2.11')] };

  it('finds a device by its name, by the folder its name makes, or by its address', () => {
    const got = nodesForBackupDevices(doc([pageA, pageB], 'a'), [
      { device: 'example-sw-a', address: null },
      { device: 'EXAMPLE-SW-B', address: '192.0.2.12' },
    ]);
    expect(got).toEqual({ pageId: 'a', ids: ['n1', 'n2'], found: 2 });
    const byFolder = nodesForBackupDevices(doc([pageA, pageB], 'b'), [{ device: 'Core-switch-1', address: null }]);
    expect(byFolder).toEqual({ pageId: 'b', ids: ['n4'], found: 1 });
  });

  it('keeps to the page in view when it has any, and goes to the page with the most otherwise', () => {
    const devices = [{ device: 'EXAMPLE-SW-A', address: null }, { device: 'Core-switch-1', address: null }];
    expect(nodesForBackupDevices(doc([pageA, pageB], 'a'), devices)).toEqual({ pageId: 'a', ids: ['n1'], found: 2 });
    const third = { id: 'c', nodes: [node('n6', 'Unrelated')] };
    expect(nodesForBackupDevices(doc([pageA, pageB, third], 'c'), devices)).toEqual({ pageId: 'b', ids: ['n4', 'n5'], found: 2 });
  });

  it('reads the address a shared folder adds to a device name', () => {
    const got = nodesForBackupDevices(doc([pageA], 'a'), [{ device: 'Switch (192.0.2.12)', address: null }]);
    expect(got.ids).toEqual(['n2']);
  });

  it('says so when none is drawn', () => {
    expect(nodesForBackupDevices(doc([pageA], 'a'), [{ device: 'EXAMPLE-SW-Z', address: '192.0.2.50' }])).toEqual({ pageId: null, ids: [], found: 0 });
  });
});

describe('searchSummary', () => {
  const result: ConfigSearchResult = {
    hits: [
      { device: 'EXAMPLE-SW-A', folder: 'EXAMPLE-SW-A', file: 'f1', line: 3, text: 'ip http server', section: [] },
      { device: 'EXAMPLE-SW-A', folder: 'EXAMPLE-SW-A', file: 'f1', line: 9, text: 'ip http server', section: [] },
    ],
    devices: [
      { device: 'EXAMPLE-SW-A', folder: 'EXAMPLE-SW-A', file: 'f1', address: '192.0.2.11', count: 2 },
      { device: 'EXAMPLE-SW-B', folder: 'EXAMPLE-SW-B', file: 'f2', address: '192.0.2.12', count: 0 },
      { device: 'EXAMPLE-SW-C', folder: 'EXAMPLE-SW-C', file: 'f3', address: null, count: 0 },
    ],
    noCapture: [],
    leftOut: [],
    truncated: false,
  };

  it('splits the devices into those with the line and those without', () => {
    const s = searchSummary(result);
    expect(s.withIt.map((d) => d.device)).toEqual(['EXAMPLE-SW-A']);
    expect(s.without.map((d) => d.device)).toEqual(['EXAMPLE-SW-B', 'EXAMPLE-SW-C']);
    expect(s.lines).toBe(2);
  });
});
