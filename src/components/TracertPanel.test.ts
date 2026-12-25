/**
 * A hop is the address that answered, however traceroute printed it.
 *
 * A trace run from this machine keeps each hop as the tool printed it:
 * `_gateway (192.168.77.1)`, `10.40.50.9 (10.40.50.9)`, `[192.168.1.1]`
 * after a name on Windows. Those whole strings were compared with a
 * crawled device's bare address, so no hop was ever named by its device,
 * and a trace that reached its target was drawn as one that had stopped.
 */
import { describe, expect, it } from 'vitest';

import { measuredPath } from './TracertPanel';

const hop = (n: number, host: string | null, rttMs: number | null = 1) => ({ hop: n, probes: [{ host, rttMs }] });

describe('a path measured from this machine', () => {
  const nameOf = (address: string) => (address === '192.168.77.1' ? 'CORE' : address === '10.40.50.9' ? 'WEB-01' : null);

  it('names a hop by the device that holds the address in brackets', () => {
    const out = measuredPath([hop(1, '_gateway (192.168.77.1)', 0.6), hop(2, '10.40.50.9 (10.40.50.9)', 3)] as never, '10.40.50.9', nameOf);
    expect(out.kind).toBe('delivered');
    expect(out.paths[0]!.map((h) => h.device)).toEqual(['CORE', 'WEB-01']);
    // The address is what the hop is known by afterwards.
    expect(out.paths[0]![0]!.prefix).toBe('192.168.77.1');
  });

  it('reads the square brackets Windows prints after a name', () => {
    const out = measuredPath([hop(1, 'core.example.test [192.168.77.1]'), hop(2, '10.40.50.9')] as never, '10.40.50.9', nameOf);
    expect(out.kind).toBe('delivered');
    expect(out.paths[0]![0]!.device).toBe('CORE');
  });

  it('knows a target that is a name by the address it was traced to', () => {
    const hops = [hop(1, '192.168.77.1'), hop(2, 'edge-7.example.test (10.40.50.9)')] as never;
    expect(measuredPath(hops, 'www.example.test', nameOf, '10.40.50.9').kind).toBe('delivered');
    expect(measuredPath(hops, 'www.example.test', nameOf, '10.40.50.10').kind).toBe('unreachable');
  });

  it('still says where a trace stopped that did not arrive', () => {
    const out = measuredPath([hop(1, '_gateway (192.168.77.1)'), hop(2, null, null)] as never, '10.40.50.9', nameOf);
    expect(out.kind).toBe('unreachable');
  });
});
