import { writeFileSync } from 'fs';
import { describe, expect, it } from 'vitest';

import { advisoryDevice, backupCheck, backupInput, baselineInput, connectedScope, deviceNote, deviceKeys, clientError, collectionInput, compareLiveInput, pageNote, neighboursInput, pathLiveInput, pathRequest, topologyViewOptions, crawlInput, credentialInput, eventRow, probeConfig, projectPackage, saveCredential, saveProjectArgs, leanDocument, LEAN_SAVES, sweepOptions, visioDrawing, terminalLogin } from './ipcPayloads';
import type { EventRow, Probe } from '../types/domain';
import { leanWhenShorter, wholeOf } from './longStrings';
import { readText } from './sourceText.fixture';

// Every field set, and one field the backend does not declare on each object,
// which the builders must drop. Obviously fake secrets.
const extra = { injected: 'dropped' };

const probe = {
  id: 'probe-1', projectId: 'project-1', objectKind: 'node', objectId: 'node-1', name: 'Primary', kind: 'https', target: 'core-sw1.example.test',
  tcpPort: 443, intervalSeconds: 5, timeoutMs: 1000, failureThreshold: 3, recoveryThreshold: 2, warningLatencyMs: 100, enabled: true,
  maintenance: false, isPrimary: true, notes: 'kept in the document, not sent', httpPath: '/health', ignoreCertErrors: false,
  expectedAddress: '192.0.2.10', expectedBody: 'ok', udpPayload: 'ntp', dnsServer: '192.0.2.53', dnsRecord: 'A', snmpCredentialId: 'cred-snmp', ...extra,
} as unknown as Probe;

// A document as it is saved lean: two devices with one picture, a third
// with another, and two strings a person typed that start as a mark does.
const picture = `data:image/svg+xml;base64,${'QUJD'.repeat(160)}`;
const otherPicture = `data:image/png;base64,${'REVG'.repeat(150)}`;
const wholeDocument = {
  pages: [{
    id: 'page-1', name: 'Page 1',
    nodes: [
      { id: 'node-1', type: 'device', data: { label: 'CORE-SW1', imageDataUrl: picture } },
      { id: 'node-2', type: 'device', data: { label: 'CORE-SW2', imageDataUrl: picture, notes: '\u0001typed' } },
      { id: 'node-3', type: 'device', data: { label: '\u0001#0', imageDataUrl: otherPicture } },
    ],
    edges: [],
  }],
  activePageId: 'page-1',
  probes: [],
  kept: [picture, [otherPicture]],
};

const payloads: Record<string, unknown> = {
  probe_config: probeConfig(probe),
  lean_document: leanDocument({ ...leanWhenShorter(wholeDocument, 1)!, ...extra }),
  lean_document_whole: wholeDocument,
  project_package: projectPackage({
    meta: { id: 'project-1', name: 'Lab', customer: 'Example Co', site: 'HQ', ticket: 'CHG-1', engineer: 'Sam', description: '', createdAt: 1, updatedAt: 2, archived: false, ...extra },
    documentVersion: 1,
    document: { pages: [], anything: 'the document is opaque to Rust' },
    ...extra,
  } as never),
  event_row: eventRow({
    id: 'event-1', projectId: 'project-1', sessionId: 'session-1', timestampMs: 3, objectType: 'node', objectId: 'node-1', objectName: 'CORE-SW1',
    eventType: 'transition', previousStatus: 'healthy', currentStatus: 'down', probeType: 'icmp', target: '192.0.2.10', rttMs: 1.5, message: 'No reply', ...extra,
  } as EventRow),
  credential_input: credentialInput({ username: 'reader', password: 'not-a-real-password', enablePassword: 'not-a-real-enable', ...extra }),
  terminal_login: terminalLogin({ username: 'typed-user', password: 'not-a-real-password', ...extra }),
  crawl_input: crawlInput({
    seed: '192.0.2.1', subnets: ['192.0.2.0/24'], crawlClasses: ['switch'], followAnywhere: true, maxHops: 3, maxDevices: 200, secondFactor: false,
    addressPreference: 'management', interfaceName: 'Vlan1', port: 22, transport: 'ssh', vdom: 'root',
    snmp: [{ version: 'v3', community: 'not-a-real-community', username: 'reader', authProtocol: 'sha', authPassword: 'not-a-real-auth', privacy: 'aes 256', privacyPassword: 'not-a-real-priv', ...extra }],
    credentialId: 'cred-ssh', snmpCredentialIds: ['cred-snmp'], details: { routes: true, spanningTree: false, vlans: true, vrfs: true, overlay: true, ...extra },
    bindings: [{ scope: 'subnet', value: '192.0.2.0/24', credentialId: 'cred-ssh', ...extra }], reverseDns: true, concurrency: 4,
    perHostTimeoutSecs: 120, retries: 1, debugLog: true, supportCapture: true, reach: 'throughParentThenDirect', scanSubnets: ['192.0.2.0/24'], fallbackCredentialIds: ['cred-ssh-2'], projectId: 'project-1', ...extra,
  }),
  backup_input: backupInput({
    credentialId: 'cred-ssh', targets: [{ address: '192.0.2.10', name: 'CORE-SW1', commands: ['show version'], site: 'HQ', sshPort: 2222, telnetPort: 2323, ...extra }],
    kinds: ['running', 'startup'], secondFactor: false, port: 22, showCommands: ['show inventory'], paging: 'auto', filePattern: '{device}-{stamp}', snmpCopy: { credentialId: 'cred-snmp-rw', port: 161, ...extra }, tables: true, transport: 'sshThenTelnet', ...extra,
  }),
  sweep_options: sweepOptions({ timeoutMs: 800, concurrency: 64, identify: true, scanPorts: true, ports: [22, 161], ...extra }),
  topology_view_options: topologyViewOptions({ collapseBundles: true, collapseStacks: false, placeholders: true, minConfidence: 0.7, vlan: '10', vrf: 'default', seeds: ['192.0.2.1'], ...extra }),
  path_request: pathRequest({
    from: '192.0.2.50', to: '203.0.113.50', vrf: 'default', protocol: 'tcp', port: 443, sourcePort: 50000, downDevices: ['CORE1'],
    downLinks: [{ device: 'ACC1', interface: 'Gi1/0/50', ...extra }], traceroute: ['198.51.100.2', null, '203.0.113.50'], noReverse: false, ...extra,
  }),
  path_live_input: pathLiveInput({
    runId: 'col-1', credentialId: 'cred-ssh', port: 22, path: 0, ...extra,
    request: { from: '192.0.2.50', to: '203.0.113.50', vrf: 'default', protocol: 'tcp', port: 443, sourcePort: 50000, downDevices: [], downLinks: [{ device: 'ACC1', interface: 'Gi1/0/50', ...extra }], traceroute: null, noReverse: true, ...extra },
  }),
  neighbours_input: neighboursInput({ projectId: 'project-1', address: '192.0.2.10', credentialId: 'cred-ssh', port: 22, ...extra }),
  compare_live_input: compareLiveInput({
    device: 'CORE-SW1', filename: '20260101-120000-running-config-CORE-SW1-192.0.2.10-2026-01-01.txt', address: '192.0.2.10', site: 'HQ',
    credentialId: 'cred-ssh', port: 22, telnetPort: 2323, transport: 'sshThenTelnet', paging: 'auto', filePattern: '{device}-{stamp}-{kind}', ...extra,
  }),
  collection_input: collectionInput({ projectId: 'project-1', targets: '192.0.2.10\n192.0.2.11', port: 22, osHint: 'cisco_ios', roleOverride: 'switch', planOnly: false, lightOnly: true, credentialId: 'cred-ssh', keepDiagnostic: true, askAgain: false, loginClasses: ['router', 'switch'], transport: 'sshThenTelnet', hopThrough: true, connectTimeoutSecs: 8, authTimeoutSecs: 20, apiCredentialId: 'cred-api', fmcHost: '192.0.2.5', snmpCredentialId: 'cred-snmp', follow: { maxHops: 3, maxDevices: 50, subnetLimit: '192.0.2.0/24', followAnywhere: true, ...extra }, fallbackCredentialIds: ['cred-ssh-2', 'cred-ssh-3'], scanSubnets: ['192.0.2.0/24'], legacySshHosts: ['192.0.2.12'], forbidOlderSsh: true, bindings: [{ scope: 'subnet', value: '192.0.2.0/24', credentialId: 'cred-ssh-branch', ...extra }, { scope: 'device', value: '192.0.2.9', credentialId: 'cred-ssh-fw', ...extra }], secondFactor: true, atOnce: 8, perHostTimeoutSecs: 300, retries: 1, sessionRetries: 2, loginGapSecs: 5, jumpGapSecs: 2, commandPauseMs: 250, jumpServer: { host: '192.0.2.5', port: 2222, credentialId: 'cred-ssh-jump', reach: '198.51.100.0/24', ...extra }, ...extra }),
  save_credential: saveCredential({ id: 'cred-ssh', label: 'Read-only', kind: 'ssh', username: 'reader', secret: 'not-a-real-password', secondSecret: 'not-a-real-enable', detail: '', forWorkspace: false, ...extra }),
  check: backupCheck({ id: 'check-1', name: 'NTP synchronised', command: 'show ntp status', expect: 'contains', pattern: 'synchronized', ignoreCase: true, block: 'line vty', severity: 'critical', roles: ['router'], ...extra }),
  baseline_input: baselineInput({ id: 'baseline-1', name: 'Access switches', groupKind: 'role', groupValue: 'access', ignore: ['^snmp-server location '], text: 'hostname {{host}}\nntp server 192.0.2.123\n', ...extra }),
  connected_scope: connectedScope({ switches: ['SW-TEST-1'], vlans: ['10'], kinds: ['printer'], text: 'desk', needsReview: true, includeGone: false, ...extra }),
  device_note: deviceNote({ kind: 'printer', owner: 'Example Team', location: 'Example Room', notes: 'Example note', ...extra }),
  advisory_device: advisoryDevice({ key: 'node-1', label: 'EDGE-FW1', vendor: 'Example Vendor', model: 'EX-100', software: 'Example OS Version 1.2.3', platform: 'cisco_ios', version: '17.9.4a', ...extra }),
  device_keys: deviceKeys({ site: 'Example Site', role: 'access', vendor: 'Cisco', tags: ['floor-2'], ...extra }),
  page_note: pageNote({ ageSeconds: 3, upSeconds: 1340, devices: 150, links: 190, pages: 2, inFront: 152, monitoring: true, jobs: 1, shells: 2, lastAction: 'page-switch', lastActionSeconds: 12, heapMb: 38, ...extra }),
  client_error: clientError({ where: 'The tools', kind: 'TypeError', message: "Cannot read properties of null (reading 'host')", stack: 'TypeError: x\n    at HostKeySettings (http://localhost:1420/src/components/HostKeySettings.tsx:81:31)', ...extra }),
  visio_drawing: visioDrawing({
    title: 'Lab', ...extra,
    glyphs: [{ deviceType: 'core-switch', svg: '<svg viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.6"><rect x="2" y="8" width="20" height="8" rx="1.5"></rect></svg>', ...extra }],
    images: [{ id: 'image-1', dataUrl: 'data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAxMCAxMCI+PHJlY3Qgd2lkdGg9IjEwIiBoZWlnaHQ9IjEwIiBmaWxsPSIjMDA3MGMwIi8+PC9zdmc+', ...extra }],
    pages: [{ name: 'Core', width: 1584, height: 1224, ...extra,
      shapes: [{ id: 'a', name: 'CORE-SW1', x: 0, y: 0, width: 76, height: 76, deviceType: 'core-switch', caption: ['192.0.2.10'], fill: '#ffffff', line: '#0e7490',
        data: [{ label: 'Serial', value: 'FOC0000X0AA', ...extra }], icon: [15, 4, 46, 46], outline: false, ...extra },
      { id: 'b', name: 'EDGE-FW1', x: 300, y: 0, width: 160, height: 60, deviceType: 'firewall', icon: [10, 15, 30, 30], outline: true, image: 'image-1', font: { face: 'Times New Roman', size: 14, bold: true, italic: true, color: '#112233', ...extra }, ...extra }],
      links: [{ from: 'a', to: 'a', label: 'Gi0/1', points: [[10, 20]], sourcePort: 'Gi0/1', targetPort: 'Gi0/2', sourcePoint: [38, 0], targetPoint: [38, 76],
        route: 'step', color: '#0070c0', weight: 2, pattern: 'dashed', arrows: 'forward', double: true, data: [{ label: 'Kind', value: 'cable', ...extra }],
        labelFont: { face: 'Arial', size: 12, ...extra }, portFont: { face: 'Consolas', bold: true, ...extra }, ...extra }],
      zones: [{ name: 'Server room', x: -20, y: -20, width: 400, height: 300, fill: '#f2f2f2', line: '#7f7f7f', ...extra }],
      notes: [{ text: 'Change window', x: 200, y: 200, width: 160, height: 60, font: { face: 'Consolas', size: 13, ...extra }, ...extra }] }],
  }),
};

const fixture = (name: string) => new URL(`../../src-tauri/fixtures/ipc/${name}.json`, import.meta.url);

describe('what the backend is sent', () => {
  for (const [name, payload] of Object.entries(payloads)) {
    it(`${name} matches its fixture, with nothing undeclared`, () => {
      const json = `${JSON.stringify(payload, null, 2)}\n`;
      if (process.env.UPDATE_IPC_FIXTURES) writeFileSync(fixture(name), json);
      expect(json).not.toContain('injected');
      expect(json).toBe(readText(fixture(name)));
    });
  }

  it('a document whose pictures repeat is saved lean, each picture once, and reads back as it was', () => {
    const meta = { id: 'project-1', name: 'Example', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 2, archived: false };
    const big = `data:image/svg+xml;base64,${'QUJD'.repeat(6000)}`;
    const nodes = Array.from({ length: 40 }, (_, i) => ({ id: `node-${i}`, type: 'device', data: { label: `SW-TEST-${i}`, imageDataUrl: big } }));
    const document = { pages: [{ id: 'page-1', name: 'Page 1', nodes, edges: [] }], activePageId: 'page-1', probes: [] };
    const args = saveProjectArgs({ meta, documentVersion: 1, document }, 7, 'w-example') as {
      package: { document: unknown; document_version: number; meta: { id: string } }; lean?: { text: string; strings: string[] }; knownUpdatedAt: number | null; workspaceId: string | null;
    };
    expect(Object.keys(args).sort()).toEqual(['knownUpdatedAt', 'lean', 'package', 'workspaceId']);
    expect(args.package.document).toBeNull();
    expect(args.package.meta.id).toBe('project-1');
    expect(args.knownUpdatedAt).toBe(7);
    expect(args.workspaceId).toBe('w-example');
    expect(args.lean!.strings).toEqual([big]);
    expect(args.lean!.text).not.toContain('QUJD');
    // What is sent is a fortieth of the document, and all of it.
    const sent = JSON.stringify(args).length;
    expect(sent).toBeLessThan(JSON.stringify(document).length / 20);
    expect(wholeOf(args.lean!)).toEqual(document);
  });

  it('a document that would be little shorter lean is saved as it always was', () => {
    const meta = { id: 'project-1', name: 'Example', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 2, archived: false };
    // One picture on one device, and one on two that saves less than the bar.
    const once = `data:image/svg+xml;base64,${'QUJD'.repeat(100000)}`;
    const twice = 'x'.repeat(LEAN_SAVES - 1);
    const document = { pages: [{ id: 'page-1', name: 'Page 1', nodes: [{ id: 'a', data: { imageDataUrl: once } }, { id: 'b', data: { imageDataUrl: twice } }, { id: 'c', data: { imageDataUrl: twice } }], edges: [] }], activePageId: 'page-1', probes: [] };
    const args = saveProjectArgs({ meta, documentVersion: 1, document }, undefined, undefined);
    expect(args).toEqual({ package: projectPackage({ meta, documentVersion: 1, document }), knownUpdatedAt: null, workspaceId: null });
    expect((args.package as { document: unknown }).document).toBe(document);
    // One character more saved, and it goes lean.
    const more = { ...document, pages: [{ ...document.pages[0]!, nodes: [...document.pages[0]!.nodes, { id: 'd', data: { imageDataUrl: 'y'.repeat(600) } }, { id: 'e', data: { imageDataUrl: 'y'.repeat(600) } }] }] };
    expect(Object.keys(saveProjectArgs({ meta, documentVersion: 1, document: more }, undefined, undefined))).toContain('lean');
  });

  // The two ticks added were dropped here, so a crawl asked
  // for its VRF tables or its overlay never read either.
  it('sends the per-VRF and overlay ticks with the crawl', () => {
    const out = crawlInput({ seed: '192.0.2.1', details: { routes: false, spanningTree: false, vlans: false, vrfs: true, overlay: true } }) as { details: Record<string, boolean> };
    expect(out.details).toEqual({ routes: false, spanningTree: false, vlans: false, vrfs: true, overlay: true });
  });

  // The saved-login rules were never sent with a collector run: every
  // device was offered the run's first login, whatever a rule said.
  it('sends the saved-login rules with a collection, ids only', () => {
    const out = collectionInput({ projectId: 'project-1', targets: '192.0.2.1', bindings: [{ scope: 'vendor', value: 'fabrikam', credentialId: 'cred-ssh-vendor', password: 'not-sent' }] }) as { bindings: unknown[] };
    expect(out.bindings).toEqual([{ scope: 'vendor', value: 'fabrikam', credentialId: 'cred-ssh-vendor' }]);
  });

  // The tick that forbids a second connection with the older SSH
  // algorithms was not among the fields sent, so a run could not be told.
  it('sends the tick that forbids the older SSH algorithms for devices not named', () => {
    const out = collectionInput({ projectId: 'project-1', targets: '192.0.2.1', legacySshHosts: ['192.0.2.12'], forbidOlderSsh: true }) as { legacySshHosts: string[]; forbidOlderSsh: boolean };
    expect(out.forbidOlderSsh).toBe(true);
    expect(out.legacySshHosts).toEqual(['192.0.2.12']);
  });

  // A jump server travels as its address, its reach and its own saved
  // login's id: never a secret, and never the device's login.
  it('sends a jump server by vault id only', () => {
    const out = collectionInput({ projectId: 'project-1', targets: '192.0.2.1', jumpServer: { host: '192.0.2.5', credentialId: 'cred-ssh-jump', reach: '', password: 'not-sent' } }) as { jumpServer: unknown };
    expect(out.jumpServer).toEqual({ host: '192.0.2.5', credentialId: 'cred-ssh-jump', reach: '' });
  });

  it('keeps a probe\'s document-only fields out of what the engine is sent', () => {
    const sent = payloads.probe_config as Record<string, unknown>;
    expect(sent).not.toHaveProperty('is_primary');
    expect(sent).not.toHaveProperty('notes');
    expect(sent).toHaveProperty('snmp_credential_id', 'cred-snmp');
  });
});
