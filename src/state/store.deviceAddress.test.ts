/** The register edits a device's own address, which may be written with its
 *  prefix. The register shows it without; another field of the same row
 *  edited, the prefix is still on the device. */
import { afterEach, describe, expect, it } from 'vitest';

import { useStore, type TopoNode } from './store';

const page = (address: string) =>
  useStore.setState((st) => ({
    doc: {
      ...st.doc,
      probes: [],
      pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, edges: [], nodes: address ? [{ id: 'a', type: 'device', position: { x: 0, y: 0 }, data: { label: 'EDGE-1', deviceType: 'router', tags: [], addresses: [{ id: 'x', address, label: 'Gi0/1' }] } } as unknown as TopoNode] : [] } : p)),
    },
    past: [],
    future: [],
  }));
const written = () => (useStore.getState().doc.pages[0]!.nodes[0]!.data as { addresses: { address: string }[] }).addresses[0]!.address;
afterEach(() => page(''));

describe('a device address edited from the register', () => {
  it('keeps the prefix it is written with while the address is the same', () => {
    page('192.0.2.1/24');
    expect(useStore.getState().editDeviceAddress('a', 'x', { address: '192.0.2.1', mac: '02:00:00:00:00:01' })).toBeNull();
    expect(written()).toBe('192.0.2.1/24');
  });

  it('is the one typed where it is another', () => {
    page('192.0.2.1/24');
    expect(useStore.getState().editDeviceAddress('a', 'x', { address: '192.0.2.9' })).toBeNull();
    expect(written()).toBe('192.0.2.9');
  });
});
