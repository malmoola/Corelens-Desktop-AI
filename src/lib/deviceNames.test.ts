import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { knownDevices, looksLikeIp, macDigits, preferredDrawing, resolveDevice } from './deviceNames';
import type { ProjectDocument } from '../state/store';

/** The cases the assistant's tools read as well: one rule, two readers. */
const shared = JSON.parse(readFileSync(resolve(__dirname, '../../src-tauri/fixtures/device-names.json'), 'utf8')) as {
  document: ProjectDocument;
  devices: number;
  cases: { name: string; expect: string }[];
};

describe('which device a name means', () => {
  const devices = knownDevices(shared.document);

  it('counts a device drawn on several pages once', () => {
    expect(devices).toHaveLength(shared.devices);
    const sw1 = devices.find((d) => d.drawings.some((x) => x.node.id === 'n1'))!;
    expect(sw1.drawings.map((x) => x.pageName)).toEqual(['Overview', 'Core', 'Servers']);
    // The drawing with the saved login stands for it, not the first drawn.
    expect(preferredDrawing(sw1).node.id).toBe('n1');
  });

  it.each(shared.cases)('resolves $name as the shared cases say', ({ name, expect: wanted }) => {
    const r = resolveDevice(devices, name);
    const got = r.kind === 'one' ? preferredDrawing(r.device).node.id : r.kind === 'many' ? 'ambiguous' : 'none';
    expect(got).toBe(wanted);
  });

  it('keeps two things of one name apart when their addresses differ or they share a page', () => {
    const edges = devices.filter((d) => (d.drawings[0]!.node.data as { label: string }).label === 'FW-EDGE');
    expect(edges.map((d) => d.drawings.map((x) => x.node.id))).toEqual([['n5'], ['n6', 'n10']]);
  });

  it('tells an address from a name, and reads a MAC in any spelling', () => {
    expect(looksLikeIp('192.0.2.10')).toBe(true);
    expect(looksLikeIp('2001:db8::10')).toBe(true);
    expect(looksLikeIp('sw1.example.test')).toBe(false);
    expect(looksLikeIp('999.0.2.10')).toBe(false);
    expect(macDigits('0200.5e00.5301')).toBe('02005e005301');
    expect(macDigits('02-00-5E-00-53-01')).toBe('02005e005301');
    expect(macDigits('02:00:5e')).toBe('');
  });
});
