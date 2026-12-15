import { describe, expect, it } from 'vitest';

import type { CrawlResult } from './ipc';
import { asPathDevices } from './pathDevices';
import { tracePath } from './pathTrace';

// A firewall whose default route leaves by wan1 for a provider's address,
// with a crawled router heard on that same interface. The way out is
// listed first, as a collection's view may list it.
const wayOut = { deviceId: '203.0.113.1', shortName: '203.0.113.1', localInterface: 'wan1', discoveredBy: 'defaultRoute', addresses: [{ ip: '203.0.113.1', interface: null, isManagement: false }] };
const heard = { deviceId: 'EDGE-RTR', shortName: 'EDGE-RTR', localInterface: 'wan1', discoveredBy: 'lldp', addresses: [] };
const route = (prefix: string, nextHops: string[], iface: string | null, protocol = 'static') => ({ family: 4 as const, prefix, code: 'S', protocol, nextHops, interface: iface, distance: 1, metric: 0 });
const result = {
  devices: [
    {
      hostname: 'FW-A', address: '192.0.2.1', addresses: [{ ip: '192.0.2.1', interface: 'lan', isManagement: true }], neighbors: [wayOut, heard],
      routes: [route('0.0.0.0/0', ['203.0.113.1'], 'wan1')], attached: [],
    },
    {
      hostname: 'EDGE-RTR', address: '192.0.2.9', addresses: [{ ip: '192.0.2.9', interface: null, isManagement: true }], neighbors: [],
      routes: [route('198.51.100.0/24', [], 'Gi0/1', 'connected')], attached: [],
    },
  ],
  notVisited: [], failures: [], cancelled: false,
} as unknown as CrawlResult;

describe("Path-Trace's reading of a crawl", () => {
  it('takes who is cabled to an interface, and not the next hop of a default route, as its neighbour', () => {
    const fw = asPathDevices(result).find((d) => d.hostname === 'FW-A')!;
    expect(fw.neighbours).toEqual([{ localInterface: 'wan1', name: 'EDGE-RTR' }]);
  });

  it('so a path goes on to the device heard on the interface the default route leaves by', () => {
    const traced = tracePath({ devices: asPathDevices(result), from: 'FW-A', to: '198.51.100.20' });
    expect(traced.paths[0]?.map((h) => h.device)).toEqual(['FW-A', 'EDGE-RTR']);
  });

  it('reads nothing where there is no result', () => {
    expect(asPathDevices(null)).toEqual([]);
  });
});
