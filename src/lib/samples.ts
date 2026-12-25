/**
 * Sample projects. Addresses come from RFC 5737 documentation ranges plus
 * RFC 1918 space and localhost — no real customer names, no production
 * addresses, no credentials.
 *
 * 127.0.0.1 is used for the one node that should reliably come up healthy on
 * any machine, so a new user can see the animation working immediately. The
 * 192.0.2.0/24 targets will not answer, which is what makes the failure path
 * demonstrable without touching anyone's network.
 */
import type { ProjectDocument, TopoEdge, TopoNode } from '../state/store';
import { DEFAULTS } from '../theme';
import { emptyDocument } from '../state/store';
import { uid } from './id';
import { PROBE_DEFAULTS, type DeviceInventory, type DeviceNodeData, type DeviceType, type InventoryPort, type LinkHealthRuleType, type Probe } from '../types/domain';

interface Spec {
  key: string;
  label: string;
  x: number;
  /** Which row it stands in, the topmost 0. */
  row: number;
  type: DeviceType;
  address?: string;
  probeName?: string;
}

interface LinkSpec {
  from: string;
  to: string;
  sourcePort?: string;
  targetPort?: string;
  label?: string;
  rule?: LinkHealthRuleType;
}

/** The square a device's symbol is drawn in. */
const SYMBOL = 76;
/** The box each `Spec` position is the corner of: the samples were laid out
 *  when a device was a 176x96 card. Its symbol sits in the middle of that
 *  box, which is where reading the document used to move it. */
const LAID_OUT = { width: 176, height: 96 };
/** From one row to the next: a symbol, the name and address and status under
 *  it, and room between those and the next symbol for a link's label and the
 *  port at either end. */
const ROW = 200;

function build(nodes: Spec[], links: LinkSpec[], noteBody: string): ProjectDocument {
  const doc = emptyDocument();
  const page = doc.pages[0]!;
  const ids = new Map<string, string>();

  for (const s of nodes) {
    const id = uid();
    ids.set(s.key, id);
    const node: TopoNode = {
      id,
      type: 'device',
      position: { x: s.x + (LAID_OUT.width - SYMBOL) / 2, y: s.row * ROW + (LAID_OUT.height - SYMBOL) / 2 },
      width: SYMBOL,
      height: SYMBOL,
      data: {
        label: s.label,
        deviceType: s.type,
        tags: [],
        addresses: s.address
          ? [{ id: uid(), label: s.probeName ?? 'Management', address: s.address, isPrimary: true }]
          : [],
        locked: false,
        maintenance: false,
        showDetails: true,
      },
    };
    page.nodes.push(node);

    if (s.address) {
      const probe: Probe = {
        id: uid(),
        projectId: '',
        objectKind: 'node',
        objectId: id,
        name: s.probeName ?? 'Management',
        kind: 'icmp',
        target: s.address,
        tcpPort: null,
        ...PROBE_DEFAULTS,
        enabled: true,
        maintenance: false,
        isPrimary: true,
      };
      doc.probes.push(probe);
    }
  }

  for (const l of links) {
    const source = ids.get(l.from);
    const target = ids.get(l.to);
    if (!source || !target) continue;
    const edge: TopoEdge = {
      id: uid(),
      source,
      target,
      sourceHandle: 'b',
      targetHandle: 't',
      type: 'live',
      data: {
        sourcePortLabel: l.sourcePort ?? '',
        targetPortLabel: l.targetPort ?? '',
        label: l.label ?? '',
        pathType: 'smoothstep',
        direction: 'both',
        width: 2,
        color: DEFAULTS.linkColor,
        enabled: true,
        maintenance: false,
        healthRule: { type: l.rule ?? 'both-endpoints' },
      },
    };
    page.edges.push(edge);
  }

  page.nodes.push({
    id: uid(),
    type: 'note',
    position: { x: 620, y: 40 },
    width: 300,
    height: 210,
    data: {
      title: 'Change note',
      body: noteBody,
      variant: 'change',
      fontSize: 12,
      // Left unset so the sample note follows the ground like any other,
      // rather than arriving as a dark block on a white page.
      locked: false,
    },
  });

  return doc;
}

/** The branch office drawing, shared by its sample and the guided tour. */
function branchOffice(): ProjectDocument {
  return (
      build(
        [
          { key: 'net', label: 'Internet', x: 320, row: 0, type: 'internet' },
          { key: 'isp', label: 'ISP gateway', x: 320, row: 1, type: 'router', address: '192.0.2.1', probeName: 'WAN1' },
          { key: 'fw', label: 'Edge firewall', x: 320, row: 2, type: 'firewall', address: '127.0.0.1', probeName: 'Management' },
          { key: 'core', label: 'Core switch', x: 320, row: 3, type: 'core-switch', address: '192.0.2.10' },
          { key: 'acc', label: 'Access switch 1', x: 120, row: 4, type: 'access-switch', address: '192.0.2.11' },
          { key: 'wlc', label: 'Wireless controller', x: 520, row: 4, type: 'wireless-controller', address: '192.0.2.20' },
          { key: 'ap1', label: 'Wireless AP 1', x: 400, row: 5, type: 'access-point', address: '192.0.2.21' },
          { key: 'ap2', label: 'Wireless AP 2', x: 620, row: 5, type: 'access-point', address: '192.0.2.22' },
          { key: 'app', label: 'Application server', x: 120, row: 5, type: 'server', address: '192.0.2.50' },
        ],
        [
          { from: 'net', to: 'isp', targetPort: 'WAN1', rule: 'follow-target' },
          { from: 'isp', to: 'fw', sourcePort: 'ge-0/0/0', targetPort: 'port1', label: 'Primary ISP' },
          { from: 'fw', to: 'core', sourcePort: 'port3 / Po10', targetPort: 'Te1/0/48 / Po10', label: '10 Gb LACP — VLANs 10,20,30' },
          { from: 'core', to: 'acc', sourcePort: 'Gi1/0/1', targetPort: 'Gi1/0/48', label: 'Trunk VLAN 10,20' },
          { from: 'core', to: 'wlc', sourcePort: 'Gi1/0/2', targetPort: 'port1', label: 'Mgmt VLAN 20' },
          { from: 'wlc', to: 'ap1', label: 'CAPWAP' },
          { from: 'wlc', to: 'ap2', label: 'CAPWAP' },
          { from: 'acc', to: 'app', sourcePort: 'Gi1/0/10', label: 'Access VLAN 30' },
        ],
        '## Pre-check\n- [ ] Baseline ping to all management IPs\n- [ ] Config backup taken\n\n## Implementation\n- [ ] Cut ISP to new circuit\n\n## Validation\n- [ ] All nodes green for 5 minutes\n\n## Rollback\n- [ ] Restore previous WAN config',
      ));
}

/** The branch office with invented crawl results on its switches, so
 *  every step of the tour has something to show, and the tour itself. */
function guidedTour(): ProjectDocument {
  const doc = branchOffice();
  const port = (name: string, status: string, vlan: number | undefined, extra: Partial<InventoryPort> = {}): InventoryPort => ({
    port: name, status, speed: status === 'connected' ? '1000' : 'auto', duplex: status === 'connected' ? 'full' : 'auto',
    mode: vlan === undefined ? 'trunk' : 'access', vlan, errors: { input: 0, crc: 0, output: 0, collisions: 0, resets: 0, drops: 0 }, ...extra,
  });
  const inventory = (ports: InventoryPort[]): DeviceInventory => ({
    collectedAt: 0, ports, routes: [], spanningTree: [],
    vlans: [{ id: 10, name: 'STAFF' }, { id: 20, name: 'WIRELESS' }, { id: 30, name: 'SERVERS' }],
  });
  for (const node of doc.pages[0]!.nodes) {
    const d = node.data as DeviceNodeData;
    if (d.label === 'Core switch') {
      d.inventory = inventory([
        port('Gi1/0/1', 'connected', undefined, { trunkVlans: '10,20' }),
        port('Gi1/0/2', 'connected', 20),
        port('Te1/0/48', 'connected', undefined, { trunkVlans: '10,20,30', speed: '10G' }),
      ]);
      d.serial = 'FOC0000X001';
      d.model = 'C9300-48P';
    }
    if (d.label === 'Access switch 1') {
      d.inventory = inventory([
        // Up, but dropping frames: the thing a link that looks green hides.
        port('Gi1/0/48', 'connected', undefined, { trunkVlans: '10,20', errors: { input: 812, crc: 790, output: 0, collisions: 0, resets: 3, drops: 41 } }),
        port('Gi1/0/10', 'connected', 30),
        port('Gi1/0/11', 'notconnect', 10),
      ]);
      d.serial = 'FOC0000X002';
      d.model = 'C9200L-48P-4G';
    }
  }
  doc.guide = { done: [] };
  return doc;
}

export const SAMPLES: Array<{
  name: string;
  description: string;
  build: () => ProjectDocument;
}> = [
  {
    name: 'Sample — Guided tour',
    description: 'A branch office with a checklist beside it: pick a device, read a link, run validation, search and make a report.',
    build: () => guidedTour(),
  },
  {
    name: 'Sample — Branch office validation',
    description:
      'Internet, ISP gateway, edge firewall, core, access, wireless controller and APs, plus an application server.',
    build: () => branchOffice(),
  },
  {
    name: 'Sample — Campus wireless',
    description: 'Firewall to core to distribution to PoE access switches and APs, plus a controller.',
    build: () =>
      build(
        [
          { key: 'fw', label: 'Campus firewall', x: 320, row: 0, type: 'firewall', address: '127.0.0.1' },
          { key: 'core', label: 'Core', x: 320, row: 1, type: 'core-switch', address: '198.51.100.1' },
          { key: 'dist', label: 'Distribution', x: 320, row: 2, type: 'distribution-switch', address: '198.51.100.2' },
          { key: 'a1', label: 'Access A', x: 140, row: 3, type: 'access-switch', address: '198.51.100.11' },
          { key: 'a2', label: 'Access B', x: 340, row: 3, type: 'access-switch', address: '198.51.100.12' },
          { key: 'wlc', label: 'Wireless controller', x: 560, row: 3, type: 'wireless-controller', address: '198.51.100.20' },
          { key: 'ap1', label: 'AP 1st floor', x: 80, row: 4, type: 'access-point', address: '198.51.100.31' },
          { key: 'ap2', label: 'AP 2nd floor', x: 280, row: 4, type: 'access-point', address: '198.51.100.32' },
        ],
        [
          { from: 'fw', to: 'core', sourcePort: 'port2', targetPort: 'Te1/1/1', label: 'Uplink' },
          { from: 'core', to: 'dist', sourcePort: 'Te1/1/1', targetPort: 'Te1/1/2', label: '10 Gb' },
          { from: 'dist', to: 'a1', sourcePort: 'Gi1/0/47', targetPort: 'Gi1/0/48', label: 'Trunk VLAN 20,30,40' },
          { from: 'dist', to: 'a2', sourcePort: 'Gi1/0/46', targetPort: 'Gi1/0/48', label: 'Trunk VLAN 20,30,40' },
          { from: 'dist', to: 'wlc', sourcePort: 'Gi1/0/45', targetPort: 'port1', label: 'Mgmt' },
          { from: 'a1', to: 'ap1', sourcePort: 'Gi1/0/5', label: 'PoE+' },
          { from: 'a2', to: 'ap2', sourcePort: 'Gi1/0/5', label: 'PoE+' },
        ],
        '## Wireless cutover\n- [ ] Controller reachable\n- [ ] APs joined\n- [ ] Client test on each SSID',
      ),
  },
  {
    name: 'Sample — Data centre and hybrid',
    description: 'ISP, edge router, firewall HA, core pair, hypervisors, application VIP, VPN to branch and SaaS.',
    build: () =>
      build(
        [
          { key: 'isp', label: 'ISP', x: 320, row: 0, type: 'internet' },
          { key: 'edge', label: 'Edge router', x: 320, row: 1, type: 'router', address: '203.0.113.1' },
          { key: 'fw', label: 'Firewall HA group', x: 320, row: 2, type: 'firewall', address: '127.0.0.1' },
          { key: 'core', label: 'Core pair', x: 320, row: 3, type: 'core-switch', address: '203.0.113.10' },
          { key: 'esx', label: 'Hypervisor hosts', x: 140, row: 4, type: 'vm', address: '203.0.113.20' },
          { key: 'vip', label: 'Application VIP', x: 140, row: 5, type: 'application', address: '203.0.113.30' },
          { key: 'vpn', label: 'VPN to branch', x: 560, row: 3, type: 'vpn', address: '203.0.113.40' },
          { key: 'saas', label: 'SaaS / cloud', x: 780, row: 3, type: 'private-cloud', address: '203.0.113.50' },
        ],
        [
          { from: 'isp', to: 'edge', targetPort: 'Gi0/0/0', rule: 'follow-target' },
          { from: 'edge', to: 'fw', sourcePort: 'Gi0/0/1', targetPort: 'port1', label: 'Transit' },
          { from: 'fw', to: 'core', sourcePort: 'port5 / Po1', targetPort: 'Po1', label: '2x10 Gb LACP' },
          { from: 'core', to: 'esx', sourcePort: 'Te1/0/1', targetPort: 'vmnic0', label: 'VLAN 100' },
          { from: 'esx', to: 'vip', label: 'Service', rule: 'follow-target' },
          { from: 'fw', to: 'vpn', sourcePort: 'tunnel1', label: 'IPsec VPN', rule: 'follow-target' },
          { from: 'fw', to: 'saas', label: 'Internet egress', rule: 'follow-target' },
        ],
        '## Migration window\n- [ ] Firewall HA failover tested\n- [ ] VIP responds\n- [ ] Branch VPN re-established',
      ),
  },
];
