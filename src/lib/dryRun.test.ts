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
    expect(plan.limits).toContain(t('dryRun.classicGiveUp', { minutes: 5, count: 2 }));
    expect(plan.commands).toContain('show spanning-tree');
    expect(plan.commands).not.toContain('show ip route');
    expect(plan.commands).not.toContain('show vlan brief');
    expect(plan.snmp).toMatch(/No SNMP/);
  });

  it('warns when there is no subnet limit, without promising that the way out is followed', () => {
    expect(dryRun({ ...base, subnets: [] }, label, 'x').limits[1]).toBe(t('dryRun.targetsOnly'));
    const line = dryRun({ ...base, subnets: [], followAnywhere: true }, label, 'x').limits[1];
    expect(line).toMatch(/No subnet limit/);
    expect(line).toMatch(/next hop of a default route on a public address is still not followed/);
  });

  // The crawl follows a neighbour with the run's retries and tries an
  // address only a route named once; the dry run said every silent device
  // was retried.
  it('says an address only a route named is tried once', () => {
    const line = t('dryRun.classicGiveUp', { minutes: 5, count: 2 });
    expect(line).toMatch(/retry one that does not answer 2 times/);
    expect(line).toMatch(/only a route named is tried once/);
    expect(t('dryRun.classicGiveUp', { minutes: 5, count: 1 })).toMatch(/answer 1 time;/);
  });

  // SNMP was promised to every device that refuses SSH. The crawl sends
  // an SNMP login only where there is reason to.
  it('says where no SNMP login is sent', () => {
    const one = dryRun({ ...base, snmpCount: 1 }, label, 'x').snmp;
    expect(one).toMatch(/^SNMP, 1 credential, for a device that refuses SSH/);
    expect(one).toMatch(/not sent to a public address/);
    expect(one).toMatch(/nothing read says is a network device/);
    expect(dryRun({ ...base, snmpCount: 3 }, label, 'x').snmp).toMatch(/^SNMP, 3 credentials,/);
    expect(dryRun({ ...base, snmpCount: 0 }, label, 'x').snmp).toMatch(/^No SNMP/);
  });

  // Only the form's row note said a listed range was public: the dry run
  // read as if the list were a boundary like any other.
  it('names a public range among the limits, and says the way out is still not followed', () => {
    const limits = dryRun({ ...base, subnets: ['10.20.0.0/16', '198.51.100.0/30'] }, label, 'x').limits;
    const line = t('dryRun.publicRanges', { count: 1, ranges: '198.51.100.0/30' });
    expect(limits).toContain(line);
    expect(line).toMatch(/198\.51\.100\.0\/30 is a public range/);
    expect(line).toMatch(/next hop of a default route there is still not followed/);
    const two = dryRun({ ...base, subnets: ['203.0.113.0/24', '10.20.0.0/16', '198.51.100.0/30'] }, label, 'x').limits;
    expect(two).toContain(t('dryRun.publicRanges', { count: 2, ranges: '203.0.113.0/24, 198.51.100.0/30' }));
    const none = dryRun({ ...base, subnets: ['10.20.0.0/16', '172.16.4.0/22'] }, label, 'x').limits;
    expect(none.some((l) => /public range/.test(l))).toBe(false);
    expect(dryRun({ ...base, subnets: [] }, label, 'x').limits.some((l) => /public range/.test(l))).toBe(false);
  });

  // A UniFi switch has none of the commands listed for the others; the dry
  // run listed those alone. Held against the crawler's own constants.
  it('lists what a UniFi switch is asked, the commands the crawler sends it', () => {
    const source = readText(fileURLToPath(new URL('../../crates/corelens-discover/src/unifi.rs', import.meta.url)));
    const sent = (name: string) => {
      const found = new RegExp(`^pub const ${name}: &str = "(.*)";$`, 'm').exec(source);
      expect(found, name).not.toBeNull();
      return found![1]!;
    };
    const always = ['INFO', 'DUMP', 'LLDP', 'MACS'].map(sent);
    expect(always).toEqual(['mca-cli-op info', 'mca-dump', 'swctrl lldp show', 'swctrl mac show']);
    const details = { routes: true, spanningTree: true, vlans: true, vrfs: false, overlay: false };
    expect(dryRun({ ...base, details }, label, 'x').unifiCommands).toEqual([...always, sent('CONFIG')]);
    // Its ports and VLANs are one more command, asked only with VLANs ticked.
    expect(dryRun({ ...base, details: { ...details, vlans: false } }, label, 'x').unifiCommands).toEqual(always);
    // The collector's commands are each catalog's: it lists none of its own.
    expect(dryRun({ ...base, engine: 'collector' }, label, 'x').unifiCommands).toBeUndefined();
  });

  // The login a device accepted on an earlier run is offered first, which
  // the lists per seed cannot know: both engines say so.
  it('says the listed order is for a device met for the first time', () => {
    const note = t('dryRun.rememberedLogin');
    expect(note).toMatch(/accepted a saved login on an earlier run of this project/);
    expect(note).toMatch(/after a login saved for the device itself/);
    expect(dryRun(base, label, 'x').loginsNote).toBe(note);
    expect(dryRun({ ...base, engine: 'collector' }, label, 'x').loginsNote).toBe(note);
  });

  it('says which logins a locked vault keeps out of the run, or that the run waits for it', () => {
    const more = { ...base, keptLeftOut: 2 };
    for (const engine of ['collector', 'classic'] as const) {
      expect(dryRun({ ...more, engine }, label, 'x').loginsNote).toMatch(/^The vault is locked, so the 2 logins this project keeps are left out/);
      expect(dryRun({ ...base, engine, vaultWaits: true }, label, 'x').loginsNote).toMatch(/^The vault is locked and a login chosen for this run is in it: the run waits/);
    }
  });

  // A listed public range lets a neighbour there be logged in to. What only
  // answered a scan of it is another matter, and the two engines differ.
  it('says what a scan of a public range leads to under each engine', () => {
    const subnets = ['10.20.0.0/16', '198.51.100.0/30'];
    const collector = dryRun({ ...base, engine: 'collector', subnets }, label, 'x').limits;
    const line = t('dryRun.collectorPublicScan', { count: 1, ranges: '198.51.100.0/30' });
    expect(line).toMatch(/only answered the scan is listed as not visited and not logged in to/);
    expect(collector).toContain(line);
    expect(collector.indexOf(line)).toBe(collector.indexOf(t('dryRun.publicRanges', { count: 1, ranges: '198.51.100.0/30' })) + 1);
    const classic = dryRun({ ...base, subnets }, label, 'x').limits;
    expect(classic).not.toContain(line);
    expect(classic).toContain(t('dryRun.classicPublicScan', { count: 1, ranges: '198.51.100.0/30' }));
    // Neither says anything of it where no listed range is public.
    for (const engine of ['collector', 'classic'] as const) {
      expect(dryRun({ ...base, engine, subnets: ['10.20.0.0/16'] }, label, 'x').limits.some((l) => /answered the scan/.test(l))).toBe(false);
    }
    // And the first sentence no longer says a listing is the only reason anything there is logged in to.
    expect(t('dryRun.publicRanges', { count: 1, ranges: '198.51.100.0/30' })).toMatch(/a neighbour there is logged in to only because the range is listed/);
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
    expect(plan.limits).toContain(t('dryRun.collectorAtOnce', { count: 16 }));
    expect(plan.limits).toContain(t('dryRun.collectorPush'));
    expect(plan.limits).toContain(t('dryRun.collectorGiveUp', { minutes: 5, count: 2 }));
    expect(plan.limits).toContain(t('dryRun.collectorHop'));
    expect(plan.limits).toContain(t('dryRun.collectorRemembered'));
    expect(plan.snmp).toBe(t('dryRun.collectorSnmp'));
    const plain = dryRun({ ...base, concurrency: 4, secondFactor: false, hopThrough: false, snmpSaved: false, retries: 0 }, label, 'x');
    expect(plain.limits).toContain(t('dryRun.collectorAtOnce', { count: 4 }));
    expect(plain.limits).not.toContain(t('dryRun.collectorPush'));
    expect(plain.limits).not.toContain(t('dryRun.collectorHop'));
    expect(plain.limits).toContain(t('dryRun.collectorGiveUp', { minutes: 5, count: 0 }));
    expect(plain.snmp).toMatch(/No SNMP/);
  });

  // The collector takes as many at once as At once offers, and the dry run
  // says the number asked, with no lower limit of its own.
  it('says as many at once as were asked, above 8 as well', () => {
    for (const count of [8, 16, 32]) {
      const limits = dryRun({ ...base, concurrency: count }, label, 'x').limits;
      expect(limits).toContain(t('dryRun.collectorAtOnce', { count }));
      expect(limits.join(' ')).not.toMatch(/at most 8/);
    }
  });

  // A range's answers were said to be collected in its place among the
  // seeds; they are collected after the seeds named singly.
  it('says a range is collected after the seeds named singly, and which of its answers are left alone', () => {
    const line = t('dryRun.collectorRangeSwept', { addresses: 6, logins: 'x' });
    expect(line).not.toMatch(/in its place/);
    expect(line).toMatch(/after the seeds named singly and what they lead to/);
    expect(line).toMatch(/not ticked under Log in to/);
  });

  // Every silent device was said to be retried; a neighbour the run only
  // followed is tried once.
  it('says a followed neighbour is tried once', () => {
    const line = t('dryRun.collectorGiveUp', { minutes: 5, count: 2 });
    expect(line).toMatch(/retry a seed, a scan answer or a device collected before that does not answer 2 times/);
    expect(line).toMatch(/neighbour followed for the first time is tried once/);
    expect(t('discover.retriesTitle')).toMatch(/tried once/);
  });

  // SNMP was promised to every device that refuses SSH, a provider's
  // router at the end of a route and whatever answered a scan included.
  it('says where the SNMP login is never sent', () => {
    const snmp = dryRun(base, label, 'x').snmp;
    expect(snmp).toBe(t('dryRun.collectorSnmp'));
    expect(snmp).toMatch(/not sent to a public address unless that address is itself a seed/);
    expect(snmp).toMatch(/nothing collected says is a network device/);
  });

  // A public range among the limits is permission, not a boundary, and
  // even then the way out is not followed.
  it('names a public range among the limits and does not predict that the way out is followed', () => {
    const limits = dryRun({ ...base, subnets: ['10.20.0.0/16', '198.51.100.0/30'] }, label, 'x').limits;
    expect(limits).toContain(t('dryRun.publicRanges', { count: 1, ranges: '198.51.100.0/30' }));
    const none = dryRun({ ...base, subnets: ['10.20.0.0/16'] }, label, 'x').limits;
    expect(none.some((l) => /public range/.test(l))).toBe(false);
    // With no limit nothing public is followed at all, and the line says so.
    const open = dryRun({ ...base, subnets: [], followAnywhere: true }, label, 'x').limits;
    expect(open).toContain(t('dryRun.collectorNoLimit'));
    expect(t('dryRun.collectorNoLimit')).toMatch(/public address is drawn and never logged in to/);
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
