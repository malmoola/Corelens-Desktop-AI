import { describe, expect, it } from 'vitest';

import type { ProjectDocument, TopoNode } from '../state/store';
import { bindingsFor, ruleProblem, withPort } from './credentialBindings';

const dev = (id: string, data: Record<string, unknown>) =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label: id, deviceType: 'switch', tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, ...data } }) as unknown as TopoNode;
const doc = (nodes: TopoNode[], rules: ProjectDocument['credentialRules'] = []) =>
  ({ pages: [{ id: 'p', name: 'P', nodes, edges: [], canvas: {} }], activePageId: 'p', probes: [], credentialRules: rules }) as unknown as ProjectDocument;

describe('credential bindings', () => {
  it('binds a device’s saved credentials by each of its addresses and its name', () => {
    const got = bindingsFor(doc([
      dev('a', { hostname: 'CORE-SW1', sshCredentialId: 'c-ssh', snmpCredentialId: 'c-snmp',
        addresses: [{ id: '1', label: 'M', address: '192.0.2.10', isPrimary: true }, { id: '2', label: 'L', address: '198.51.100.1', isPrimary: false }] }),
      dev('b', { addresses: [{ id: '3', label: 'M', address: '192.0.2.11', isPrimary: true }] }),
    ]));
    expect(got).toEqual([
      { scope: 'device', value: '192.0.2.10', credentialId: 'c-ssh' },
      { scope: 'device', value: '198.51.100.1', credentialId: 'c-ssh' },
      { scope: 'device', value: 'CORE-SW1', credentialId: 'c-ssh' },
      { scope: 'device', value: '192.0.2.10', credentialId: 'c-snmp' },
      { scope: 'device', value: '198.51.100.1', credentialId: 'c-snmp' },
      { scope: 'device', value: 'CORE-SW1', credentialId: 'c-snmp' },
    ]);
  });

  it('binds each of two boxes behind one address by the port it answers on', () => {
    const at = [{ id: '1', label: 'M', address: '192.0.2.1', isPrimary: true }];
    const values = (nodes: TopoNode[]) => bindingsFor(doc(nodes)).map((b) => `${b.value} ${b.credentialId}`);
    const a = dev('a', { sshCredentialId: 'c-a', snmpCredentialId: 'c-snmp', addresses: at });
    const b = dev('b', { sshCredentialId: 'c-b', sshPort: 2202, addresses: at });
    expect(values([a, b])).toEqual([
      '192.0.2.1:22 c-a',
      '192.0.2.1:23 c-a',
      // SNMP is asked on the address, whatever port the command line is on.
      '192.0.2.1 c-snmp',
      '192.0.2.1:2202 c-b',
    ]);
    // Alone at its address, or drawn on two pages, a device is offered its
    // login on whatever port the run dials.
    expect(values([b])).toEqual(['192.0.2.1 c-b']);
    expect(values([b, dev('b2', { ...b.data })])).toEqual(['192.0.2.1 c-b']);
  });

  it('takes a device drawn on two pages for one box, on the port either drawing keeps', () => {
    const at = [{ id: '1', label: 'M', address: '192.0.2.1', isPrimary: true }];
    const pages = (...of: TopoNode[][]) =>
      ({ pages: of.map((nodes, i) => ({ id: `p${i}`, name: `Page ${i + 1}`, nodes, edges: [], canvas: {} })), activePageId: 'p0', probes: [], credentialRules: [] }) as unknown as ProjectDocument;
    const values = (d: ProjectDocument) => bindingsFor(d).map((b) => `${b.value} ${b.credentialId}`);
    // The port on one drawing, the login on the other.
    const withPort = dev('n1', { label: 'SW1', sshPort: 2222, addresses: at });
    const withLogin = dev('n2', { label: 'SW1', sshCredentialId: 'c-1', addresses: at });
    expect(values(pages([withPort], [withLogin]))).toEqual(['192.0.2.1 c-1']);
    expect(values(pages([withLogin], [withPort]))).toEqual(['192.0.2.1 c-1']);
    // Beside another box at the address, the login is for the port its device is on.
    const other = dev('n3', { label: 'SW2', sshCredentialId: 'c-2', addresses: at });
    expect(values(pages([withPort, other], [withLogin]))).toEqual(['192.0.2.1:22 c-2', '192.0.2.1:23 c-2', '192.0.2.1:2222 c-1']);
    expect(values(pages([withLogin], [withPort, other]))).toEqual(['192.0.2.1:2222 c-1', '192.0.2.1:22 c-2', '192.0.2.1:23 c-2']);
  });

  it('reads a port after an address or a subnet, and none in an IPv6 address', () => {
    expect(withPort(' 192.0.2.0/24:2222 ')).toEqual({ value: '192.0.2.0/24', port: 2222 });
    expect(withPort('[2001:db8::1]:2222')).toEqual({ value: '2001:db8::1', port: 2222 });
    for (const v of ['192.0.2.1', '2001:db8::1', 'edge.example.test', '192.0.2.1:0', '192.0.2.1:99999']) expect(withPort(v)).toEqual({ value: v, port: null });
    expect(ruleProblem({ scope: 'subnet', value: '192.0.2.0/24:2222' })).toBeNull();
    expect(ruleProblem({ scope: 'subnet', value: '192.0.2.0/24:ssh' })).toMatch(/not a subnet/);
  });

  it('adds the project’s rules after, leaving out any that are incomplete or wrong', () => {
    const got = bindingsFor(doc([], [
      { id: 'r1', scope: 'subnet', value: ' 192.0.2.0/24 ', credentialId: 'site' },
      { id: 'r2', scope: 'vendor', value: 'FortiSwitch', credentialId: 'forti' },
      { id: 'r3', scope: 'subnet', value: '192.0.2.0', credentialId: 'x' },
      { id: 'r4', scope: 'vendor', value: 'Aruba', credentialId: '' },
    ]));
    expect(got).toEqual([
      { scope: 'subnet', value: '192.0.2.0/24', credentialId: 'site' },
      { scope: 'vendor', value: 'FortiSwitch', credentialId: 'forti' },
    ]);
  });

  it('says what is wrong with a rule', () => {
    expect(ruleProblem({ scope: 'subnet', value: '192.0.2.0/24' })).toBeNull();
    expect(ruleProblem({ scope: 'subnet', value: '192.0.2.300/24' })).toMatch(/not a subnet/);
    expect(ruleProblem({ scope: 'subnet', value: '' })).toMatch(/Give a subnet/);
    expect(ruleProblem({ scope: 'vendor', value: 'aruba' })).toBeNull();
  });
});
