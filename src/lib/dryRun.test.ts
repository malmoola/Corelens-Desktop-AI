import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

import type { BindingInput } from './credentialBindings';
import { collectorLoginOrder, credentialOrder, dryRun } from './dryRun';
import { readText } from './sourceText.fixture';
import { t } from '../i18n';

const label = (id: string) => ({ core: 'Core login', site: 'Site login', forti: 'Forti login', snmp: 'SNMP' })[id] ?? id;

describe('a crawl dry run', () => {
  const base = {
    seed: '192.0.2.10, core-sw1.example.test, 198.51.100.0/29, 10.0.0.0/8, bad_name!, 203.0.113.5',
    subnets: ['192.0.2.0/24', '198.51.100.0/30'],
    maxHops: 3,
    maxDevices: 500,
    port: 22,
    concurrency: 8,
    perHostTimeoutSecs: 300,
    retries: 2,
    secondFactor: false,
    bindings: [
      { scope: 'vendor' as const, value: 'FortiSwitch', credentialId: 'forti' },
      { scope: 'subnet' as const, value: '192.0.2.0/24', credentialId: 'site' },
      { scope: 'device' as const, value: '192.0.2.10', credentialId: 'core' },
    ],
  };

  it('describes each seed without sending anything', () => {
    const plan = dryRun(base, label, 'the login typed above');
    expect(plan.seeds).toEqual([
      { kind: 'address', seed: '192.0.2.10', allowed: true, credentials: ['Core login', 'Site login (192.0.2.0/24)', 'Forti login (if a neighbour reports FortiSwitch)', 'the login typed above'] },
      { kind: 'hostname', seed: 'core-sw1.example.test' },
      { kind: 'range', seed: '198.51.100.0/29', addresses: 6, allowed: 3, credentials: ['Forti login (if a neighbour reports FortiSwitch)', 'the login typed above'] },
      { kind: 'invalid', seed: '10.0.0.0/8', reason: 'larger than a /20; sweep it first' },
      { kind: 'invalid', seed: 'bad_name!', reason: 'not an address, a range or a hostname' },
      { kind: 'address', seed: '203.0.113.5', allowed: false, credentials: ['Forti login (if a neighbour reports FortiSwitch)', 'the login typed above'] },
    ]);
  });

  it('lists the limits and only the commands the run asks for', () => {
    const plan = dryRun({ ...base, details: { routes: false, spanningTree: true, vlans: false, vrfs: false, overlay: false }, secondFactor: true }, label, 'x');
    expect(plan.limits).toContain('8 at once, logging in one at a time for the push factor');
    expect(plan.limits).toContain('Give up on a device after 5 min; retry one that does not answer 2 times');
    expect(plan.commands).toContain('show spanning-tree');
    expect(plan.commands).not.toContain('show ip route');
    expect(plan.commands).not.toContain('show vlan brief');
    expect(plan.snmp).toMatch(/No SNMP/);
  });

  it('warns when there is no subnet limit', () => {
    expect(dryRun({ ...base, subnets: [] }, label, 'x').limits[1]).toMatch(/No subnet limit/);
  });

  it('orders credentials the way the crawl does: device, narrowest subnet, vendor, then the run', () => {
    expect(credentialOrder('192.0.2.200', [
      { scope: 'subnet', value: '192.0.2.0/24', credentialId: 'site' },
      { scope: 'subnet', value: '192.0.2.128/25', credentialId: 'core' },
    ], label, 'run')).toEqual(['Core login (192.0.2.128/25)', 'Site login (192.0.2.0/24)', 'run']);
  });
});

describe('a collector dry run', () => {
  const base = {
    seed: '192.0.2.10, core-sw1.example.test, 198.51.100.0/29, 10.0.0.0/8, 203.0.113.5',
    subnets: ['192.0.2.0/24', '198.51.100.0/30'],
    maxHops: 3,
    maxDevices: 500,
    port: 22,
    concurrency: 16,
    perHostTimeoutSecs: 300,
    retries: 2,
    secondFactor: true,
    engine: 'collector' as const,
    moreLogins: ['Spare login', 'the second login typed above'],
    hopThrough: true,
    snmpSaved: true,
    bindings: [
      { scope: 'vendor' as const, value: 'FortiSwitch', credentialId: 'forti' },
      { scope: 'subnet' as const, value: '192.0.2.0/24', credentialId: 'site' },
      { scope: 'device' as const, value: '192.0.2.10', credentialId: 'core' },
    ],
  };

  it('lists each seed with its logins in the order the collector offers them, a range swept whole, and no command list', () => {
    const plan = dryRun(base, label, 'the login typed above');
    const run = ['the login typed above', 'Spare login', 'the second login typed above'];
    expect(plan.seeds).toEqual([
      { kind: 'address', seed: '192.0.2.10', allowed: true, credentials: ['Core login', 'Site login (192.0.2.0/24)', ...run] },
      { kind: 'hostname', seed: 'core-sw1.example.test' },
      { kind: 'range', seed: '198.51.100.0/29', addresses: 6, allowed: 6, swept: true, credentials: run },
      { kind: 'invalid', seed: '10.0.0.0/8', reason: t('dryRun.collectorRangeTooLarge') },
      // Outside the limit and dialled anyway; the collector still follows
      // its neighbours that are inside the limit, which is said.
      { kind: 'address', seed: '203.0.113.5', allowed: false, credentials: run, note: t('dryRun.collectorOutsideSeed') },
    ]);
    // A seed inside the limit carries no such note.
    expect(plan.seeds[0]).not.toHaveProperty('note');
    // What each device is asked is its catalog's, known only once it is recognised.
    expect(plan.commands).toEqual([]);
    expect(plan.commandsNote).toBe(t('dryRun.collectorCommands'));
  });

  it('lists the pace, the time and the retries the collector is sent, and the hop and SNMP it uses', () => {
    const plan = dryRun(base, label, 'x');
    expect(plan.limits).toContain(t('dryRun.collectorAtOnceCapped', { count: 16 }));
    expect(plan.limits).toContain(t('dryRun.collectorPush'));
    expect(plan.limits).toContain('Give up on a device after 5 min; retry one that does not answer 2 times');
    expect(plan.limits).toContain(t('dryRun.collectorHop'));
    expect(plan.limits).toContain(t('dryRun.collectorRemembered'));
    expect(plan.snmp).toBe(t('dryRun.collectorSnmp'));
    const plain = dryRun({ ...base, concurrency: 4, secondFactor: false, hopThrough: false, snmpSaved: false, retries: 0 }, label, 'x');
    expect(plain.limits).toContain(t('dryRun.collectorAtOnce', { count: 4 }));
    expect(plain.limits).not.toContain(t('dryRun.collectorPush'));
    expect(plain.limits).not.toContain(t('dryRun.collectorHop'));
    expect(plain.limits).toContain('Give up on a device after 5 min; retry one that does not answer 0 times');
    expect(plain.snmp).toMatch(/No SNMP/);
  });

  it('offers a range only the logins of rules that cover all of it, and says when a rule inside it covers some addresses', () => {
    const bindings = [
      { scope: 'subnet' as const, value: '198.51.100.0/30', credentialId: 'edge' },
      { scope: 'subnet' as const, value: '198.51.100.0/24', credentialId: 'site' },
    ];
    const run = ['the login typed above', 'Spare login', 'the second login typed above'];
    const plan = dryRun({ ...base, seed: '198.51.100.0/29', bindings }, label, 'the login typed above');
    const logins = ['Site login (198.51.100.0/24)', ...run];
    expect(plan.seeds).toEqual([
      { kind: 'range', seed: '198.51.100.0/29', addresses: 6, allowed: 6, swept: true, credentials: logins, note: t('dryRun.collectorRangeOwnLogins', { logins: logins.join(', then ') }) },
    ]);
    // A device rule inside the range is said the same way; one outside it is not.
    const inside = dryRun({ ...base, seed: '198.51.100.0/29', bindings: [{ scope: 'device' as const, value: '198.51.100.5', credentialId: 'core' }] }, label, 'x');
    expect(inside.seeds[0]).toMatchObject({ kind: 'range', credentials: ['x', ...run.slice(1)], note: expect.any(String) });
    const outside = dryRun({ ...base, seed: '198.51.100.0/29', bindings: [{ scope: 'device' as const, value: '198.51.100.9', credentialId: 'core' }] }, label, 'x');
    expect(outside.seeds[0]).not.toHaveProperty('note');
  });

  it('names the port each transport logs in on', () => {
    expect(dryRun({ ...base, transport: 'telnet' }, label, 'x').limits).toContain(t('dryRun.collectorTelnet', { port: 23 }));
    expect(dryRun({ ...base, transport: 'sshThenTelnet' }, label, 'x').limits).toContain(t('dryRun.collectorSshThenTelnet', { port: 22, telnet: 23 }));
    expect(dryRun({ ...base, transport: 'telnet', port: 2323 }, label, 'x').limits).toContain(t('dryRun.collectorTelnet', { port: 2323 }));
    expect(dryRun({ ...base, transport: 'ssh' }, label, 'x').limits).toContain(t('dryRun.collectorSsh', { port: 22 }));
  });

  it('offers a seed its logins in the order the collector does, by the cases the backend is tested on', () => {
    const file = fileURLToPath(new URL('../../src-tauri/fixtures/login-order-cases.json', import.meta.url));
    const cases = JSON.parse(readText(file)) as {
      rules: BindingInput[];
      run: string;
      more: string[];
      cases: { seed: string; logins: string[] }[];
    };
    expect(cases.cases.length).toBeGreaterThanOrEqual(4);
    for (const c of cases.cases) {
      // Each login by its id alone: a subnet rule's is listed with its subnet after it.
      const offered = collectorLoginOrder(c.seed, cases.rules, (id) => id, cases.run, cases.more).map((s) => s.replace(/ \(.*\)$/, ''));
      expect(offered, c.seed).toEqual(c.logins);
    }
  });
});
