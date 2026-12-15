import { describe, expect, it } from 'vitest';

import { pluggedInto } from './pluggedInto';

const node = (id: string, label: string) => ({ id, data: { label } });
const link = (id: string, source: string, target: string, data: Record<string, unknown> = {}) => ({ id, source, target, data: { sourcePortLabel: '', targetPortLabel: '', ...data } });

describe('what a device is plugged into', () => {
  const page = {
    nodes: [node('fw', 'FW1'), node('sw', 'SW1'), node('fsw', 'FSW-1'), node('out', '203.0.113.1'), node('note', 'A note')],
    edges: [
      link('c', 'fw', 'sw', { sourcePortLabel: 'internal1', targetPortLabel: 'Gi0/1' }),
      link('m', 'fw', 'fsw', { relation: 'managed', linkKind: 'management' }),
      link('w', 'fw', 'out', { sourcePortLabel: 'wan1', relation: 'wayOut' }),
      link('r', 'fw', 'sw', { layer3: true }),
      link('t', 'sw', 'fw', { overlay: true }),
      link('l', 'note', 'fw', { kind: 'leader' }),
    ],
  };

  it('is its cables: not what it manages, its way out, a routed hop, a tunnel or a note', () => {
    expect(pluggedInto('fw', [page])).toEqual(['SW1 Gi0/1']);
    expect(pluggedInto('sw', [page])).toEqual(['FW1 internal1']);
    expect(pluggedInto('fsw', [page])).toEqual([]);
    expect(pluggedInto('out', [page])).toEqual([]);
  });
});
