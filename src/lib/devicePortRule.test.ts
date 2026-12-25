/**
 * The port of a drawn device, from the run that met it to the login that
 * dials it: kept on the device, offered in the review, never written over a
 * port somebody typed, and handed to every command that logs in.
 */
import { readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { diagramTargets, selectionTargets, targetKey, withHanded } from './backupTargets';
import { retryTargets } from './backupRun';
import { drawnPortAt, keptPort, loginPort, offeredPort, ownPort, placeText } from './devicePort';
import type { CrawledDevice } from './ipc';
import { deviceFor } from './liveCompare';
import { applyChanges, reconcile } from './reconcile';
import { sshBatch } from './selectionActions';
import { readText } from './sourceText.fixture';
import { jumpCandidates, planSsh } from './sshLaunch';
import { buildTopology } from './topology';
import { keepDevicePort } from '../components/inspector/DevicePorts';
import { drawnDeviceFor } from '../components/sshActions';
import { useStore, type TopoEdge, type TopoNode } from '../state/store';
import type { DeviceNodeData } from '../types/domain';

const at = (address: string) => [{ id: `a-${address}`, label: '', address, isPrimary: true }];
const node = (id: string, label: string, address: string, over: Partial<DeviceNodeData> = {}): TopoNode =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label, hostname: label, deviceType: 'access-switch', tags: [], addresses: at(address), locked: false, maintenance: false, showDetails: true, ...over } }) as TopoNode;
const dataOf = (n: TopoNode) => n.data as DeviceNodeData;

describe('the rule for which port a login uses', () => {
  it('is a typed port, then the device’s own, then its run’s, then none', () => {
    expect(loginPort(2222, 2200, 2022)).toBe(2222);
    expect(loginPort(null, 2200, 2022)).toBe(2200);
    expect(loginPort(undefined, undefined, 2022)).toBe(2022);
    expect(loginPort(0, 70000, null)).toBeUndefined();
  });

  it('keeps nothing on a device for the usual port, unless a run logged in elsewhere', () => {
    expect(keptPort(2222, 'ssh')).toBe(2222);
    expect(keptPort(22, 'ssh')).toBeUndefined();
    expect(keptPort(23, 'telnet')).toBeUndefined();
    expect(keptPort(22, 'telnet')).toBe(22);
    expect(keptPort(null, 'ssh')).toBeUndefined();
    // 22 typed against a run on 2222: left out, the run's would be dialled.
    expect(keptPort(22, 'ssh', 2222)).toBe(22);
  });

  it('shows a port with its address wherever it is not 22', () => {
    expect(placeText('192.0.2.1')).toBe('192.0.2.1');
    expect(placeText('192.0.2.1', 22)).toBe('192.0.2.1');
    expect(placeText('192.0.2.1', 2222)).toBe('192.0.2.1:2222');
    expect(placeText('2001:db8::1', 2222)).toBe('[2001:db8::1]:2222');
  });

  it('finds the own port of the device a run names, by its name where two share the address', () => {
    const nodes = [node('a', 'EDGE-A', '192.0.2.1'), node('b', 'EDGE-B', '192.0.2.1', { sshPort: 2202 })];
    expect(drawnPortAt(nodes, '192.0.2.1', 'EDGE-B')).toBe(2202);
    expect(drawnPortAt(nodes, '192.0.2.1', 'EDGE-A')).toBeUndefined();
    expect(drawnPortAt(nodes, '192.0.2.1', 'somebody else')).toBeUndefined();
    expect(offeredPort(nodes, { address: '192.0.2.1', name: 'EDGE-B', sshPort: 2022 }, { port: 2000, from: 'form' })).toEqual({ port: 2202, from: 'device' });
    // What the run says of the very device leads a guess for the whole run.
    expect(offeredPort([], { address: '192.0.2.1', name: 'x', sshPort: 22 }, { port: 2000, from: 'form' })).toEqual({ port: 22, from: 'run' });
  });
});

describe('what logs in to a drawn device carries its port', () => {
  it('plans a session on it, and a session through a neighbour on the neighbour’s', () => {
    const own = node('b', 'EDGE-B', '192.0.2.1', { sshPort: 2202, sshCredentialId: 'cred-1' });
    expect(planSsh(dataOf(own))).toMatchObject({ ok: true, port: 2202 });
    expect(planSsh(dataOf(node('a', 'EDGE-A', '192.0.2.1', { sshCredentialId: 'cred-1' })))).not.toHaveProperty('port');
    expect(jumpCandidates('x', [node('x', 'X', '192.0.2.9'), own], [{ source: 'x', target: 'b' }])).toEqual([{ nodeId: 'b', label: 'EDGE-B', address: '192.0.2.1', port: 2202 }]);
  });

  it('opens two boxes on one address as two', () => {
    const picked = [node('a', 'EDGE-A', '192.0.2.1'), node('b', 'EDGE-B', '192.0.2.1', { sshPort: 2202 })].map((n) => ({ id: n.id, data: dataOf(n) }));
    expect(sshBatch(picked, 'cred-1').open.map((d) => d.id)).toEqual(['a', 'b']);
  });

  it('backs up two boxes on one address as two, each with its port, and a device drawn twice once', () => {
    const [a, b] = [node('a', 'EDGE-A', '192.0.2.1'), node('b', 'EDGE-B', '192.0.2.1', { sshPort: 2202 })];
    const again = node('b2', 'EDGE-B', '192.0.2.1');
    const targets = diagramTargets([a, b, again].map(dataOf), [], '');
    expect(targets.map((x) => [x.name, x.sshPort])).toEqual([['EDGE-A', undefined], ['EDGE-B', 2202]]);
    expect(diagramTargets([again, b].map(dataOf), [], '').map((x) => [x.name, x.sshPort])).toEqual([['EDGE-B', 2202]]);
    expect(targets[0]!.key).toBe('192.0.2.1');
    expect(targets[0]).not.toHaveProperty('sshPort');
    expect(selectionTargets([a, b])).toEqual([{ address: '192.0.2.1', name: 'EDGE-A' }, { address: '192.0.2.1', name: 'EDGE-B', sshPort: 2202 }]);
    expect(targetKey({ address: '192.0.2.1', sshPort: 2202 })).not.toBe(targetKey({ address: '192.0.2.1', telnetPort: 2202 }));
    // The one that failed is the one backed up again.
    const unlisted = () => { throw new Error('it is listed'); };
    const failed = (port: number) => [{ name: 'x', address: '192.0.2.1', port, reason: 'r' }];
    expect(retryTargets(failed(2202), targets, unlisted).map((x) => x.name)).toEqual(['EDGE-B']);
    expect(retryTargets(failed(22), targets, unlisted).map((x) => x.name)).toEqual(['EDGE-A']);
    // Two of one name on one page are two boxes, whichever was drawn first,
    // and a drawing of either on another page is that one.
    const onPage = (page: string, id: string, over = {}) => ({ ...dataOf(node(id, 'Switch', '192.0.2.1', over)), page });
    const [plain, ported] = [onPage('p1', 's1', { showCommands: 'show clock' }), onPage('p1', 's2', { sshPort: 2202 })];
    const plainAgain = onPage('p2', 's3', { tags: ['spare'] });
    const portedAgain = onPage('p2', 's4', { sshPort: 2202 });
    for (const drawn of [[plain, ported], [ported, plain], [ported, plainAgain, portedAgain, plain], [plain, ported, plainAgain, portedAgain]]) {
      const two = diagramTargets(drawn, [], '');
      expect(two.map((x) => x.sshPort).sort()).toEqual([2202, undefined]);
      expect(two.find((x) => !x.sshPort)!.commands).toEqual(['show clock']);
      expect(two.find((x) => x.sshPort)!.commands).toEqual([]);
    }
    // And a capture is compared with the box its folder names.
    expect(deviceFor('EDGE-B', { address: '192.0.2.1' }, targets)?.sshPort).toBe(2202);
    expect(deviceFor('OTHER', { address: '192.0.2.1' }, targets)).toBeNull();
  });
});

const met = (hostname: string, address: string, over: Partial<CrawledDevice> = {}): CrawledDevice => ({
  hostname, address, addresses: [{ ip: address, interface: null, isManagement: true }], probeTarget: address, class: 'switch',
  platform: null, serial: null, version: null, neighbors: [], hops: 0, reachedBy: 'ssh', attached: [], ...over,
});
const review = (page: { nodes: TopoNode[]; edges: TopoEdge[] }, devices: CrawledDevice[]) => {
  const topo = buildTopology({ devices, notVisited: [] }, 'p', { existingNodes: page.nodes, existingEdges: page.edges });
  return reconcile({ page, topo, devices, inScope: null });
};
const empty = { nodes: [] as TopoNode[], edges: [] as TopoEdge[] };
const ports = (changes: ReturnType<typeof review>) => changes.filter((c) => c.aside === 'port');

describe('the port a discovery logged in on', () => {
  it('is written on a device it draws, and only where it is not the usual one', () => {
    const drawn = applyChanges(empty, review(empty, [met('EDGE-B', '192.0.2.1', { sshPort: 2202 }), met('EDGE-C', '192.0.2.3', { sshPort: 22 }), met('EDGE-D', '192.0.2.4', { telnetPort: 2323 })])).nodes;
    const of = (label: string) => dataOf(drawn.find((n) => dataOf(n).label === label)!);
    expect(of('EDGE-B').sshPort).toBe(2202);
    expect(Object.keys(of('EDGE-C'))).not.toContain('sshPort');
    expect(of('EDGE-D').telnetPort).toBe(2323);
  });

  it('is not given to a neighbour the device names', () => {
    const neighbour = { deviceId: 'ACC', shortName: 'ACC', addresses: [{ ip: '192.0.2.8', interface: null, isManagement: true }], localInterface: 'Gi1/0/1', remoteInterface: 'Gi0/1', platform: null, serial: null, capabilities: [], version: null, class: 'switch', discoveredBy: 'cdp', chassisId: null, vendor: null } as CrawledDevice['neighbors'][number];
    const drawn = applyChanges(empty, review(empty, [met('EDGE-B', '192.0.2.1', { sshPort: 2202, neighbors: [neighbour] })])).nodes;
    expect(drawn.map((n) => [dataOf(n).label, dataOf(n).sshPort])).toEqual(expect.arrayContaining([['EDGE-B', 2202], ['ACC', undefined]]));
  });

  it('fills a drawn device that keeps none, as a quiet row, ticked', () => {
    const page = { nodes: [node('b', 'EDGE-B', '192.0.2.1')], edges: [] };
    const rows = ports(review(page, [met('EDGE-B', '192.0.2.1', { sshPort: 2202 })]));
    expect(rows.map((c) => [c.kind, c.accept, c.at?.nodeId])).toEqual([['changed', true, 'b']]);
    expect(rows[0]!.details[0]).toContain('2202');
    const after = applyChanges(page, rows);
    expect(dataOf(after.nodes[0]!).sshPort).toBe(2202);
    // The same run looked at again has nothing more to offer.
    expect(ports(review({ ...page, nodes: after.nodes }, [met('EDGE-B', '192.0.2.1', { sshPort: 2202 })]))).toEqual([]);
  });

  it('never takes the place of a port the device keeps without being ticked', () => {
    const page = { nodes: [node('b', 'EDGE-B', '192.0.2.1', { sshPort: 2202 })], edges: [] };
    const changes = review(page, [met('EDGE-B', '192.0.2.1', { sshPort: 22 })]);
    expect(ports(changes).map((c) => c.accept)).toEqual([false]);
    expect(ports(changes)[0]!.details[0]).toContain('2202 → 22');
    // What is ticked to begin with leaves the port alone.
    expect(dataOf(applyChanges(page, changes.filter((c) => c.accept)).nodes[0]!).sshPort).toBe(2202);
    // Taken, the usual port is written as none.
    expect(ownPort(dataOf(applyChanges(page, ports(changes)).nodes[0]!))).toBeUndefined();
  });

  describe('goes with the address it was proven on', () => {
    // Behind a port forward: dialled at 192.0.2.1 port 2202, its own address 198.51.100.3.
    const behind = (over: Partial<CrawledDevice> = {}) => met('EDGE-B', '192.0.2.1', { sshPort: 2202, addresses: [{ ip: '192.0.2.1', interface: null, isManagement: true }, { ip: '198.51.100.3', interface: 'Vlan99', isManagement: false }], ...over });
    const main = (n: TopoNode) => dataOf(n).addresses?.find((a) => a.isPrimary)?.address;
    /** Where a login to the device goes after these changes: only ever where the run was let in, or where it went before. */
    const at = (page: { nodes: TopoNode[]; edges: TopoEdge[] }, changes: ReturnType<typeof review>) => {
      const n = applyChanges(page, changes).nodes[0]!;
      return [main(n), ownPort(dataOf(n)) ?? 22];
    };

    it('onto a device a neighbour named, both, as one row', () => {
      // As a collection draws a switch only its neighbour told of.
      const heard = applyChanges(empty, review(empty, [met('EDGE-B', '198.51.100.3', { reachedBy: 'reported' })]));
      const page = { nodes: heard.nodes, edges: [] };
      const changes = review(page, [behind()]);
      expect(changes.map((c) => [c.accept, c.aside])).toEqual([[true, undefined]]);
      expect(changes[0]!.details).toContain('SSH port: 2202');
      expect(at(page, changes)).toEqual(['192.0.2.1', 2202]);
    });

    it('is offered with the address, and neither is ticked, where the device stays managed on another', () => {
      for (const over of [{}, { discoveredVia: 'Logged in' }, { sshPort: 2022 }]) {
        const page = { nodes: [node('b', 'EDGE-B', '198.51.100.3', over)], edges: [] };
        const changes = review(page, [behind()]);
        expect(ports(changes)).toEqual([]);
        const both = changes.filter((c) => c.aside === 'mainAddress');
        expect(both.map((c) => c.accept)).toEqual([false]);
        expect(both[0]!.details.join(' ')).toContain('2202');
        expect(at(page, changes.filter((c) => c.accept))).toEqual(['198.51.100.3', 'sshPort' in over ? 2022 : 22]);
        expect(at(page, both)).toEqual(['192.0.2.1', 2202]);
      }
    });

    it('goes with the address a run moves the device to, whatever port it kept on the old one', () => {
      // The old address is on none of the device's interfaces any more.
      const page = { nodes: [node('b', 'EDGE-B', '203.0.113.9', { sshPort: 2022, discoveredVia: 'Logged in' })], edges: [] };
      const changes = review(page, [behind()]);
      expect(ports(changes)).toEqual([]);
      expect(at(page, changes.filter((c) => c.accept))).toEqual(['192.0.2.1', 2202]);
      const row = changes.find((c) => c.id === 'change:b')!;
      expect(row.details).toContain('SSH port: 2022 → 2202');
      // And back to the usual one, where that is where it answered.
      const usual = review(page, [behind({ sshPort: 22 })]);
      expect(at(page, usual.filter((c) => c.accept))).toEqual(['192.0.2.1', 22]);
    });

    it('is not paired with a loopback the crawler prefers and never dialled', () => {
      const seen = behind({ probeTarget: '198.51.100.3' });
      const drawn = { nodes: applyChanges(empty, review(empty, [seen])).nodes, edges: [] };
      expect(at(drawn, [])).toEqual(['192.0.2.1', 2202]);
      // On the usual port the preferred address is the one, as it was.
      const plain = { nodes: applyChanges(empty, review(empty, [{ ...seen, sshPort: 22 }])).nodes, edges: [] };
      expect(at(plain, [])).toEqual(['198.51.100.3', 22]);
    });
  });

  it('tells two boxes on one address apart by their ports and names', () => {
    const page = { nodes: [node('a', 'EDGE-A', '192.0.2.1', { discoveredVia: 'Logged in' })], edges: [] };
    const other = review(page, [met('EDGE-B', '192.0.2.1', { sshPort: 2202 })]);
    expect(other.map((c) => [c.kind, c.title])).toEqual([['added', 'EDGE-B']]);
    // Drawn by hand, never logged in to: a host name of its own still says so.
    const byHand = { nodes: [node('a', 'EDGE-A', '192.0.2.1')], edges: [] };
    expect(review(byHand, [met('EDGE-B', '192.0.2.1', { sshPort: 2202 })]).map((c) => [c.kind, c.title])).toEqual([['added', 'EDGE-B']]);
    // The same name on another port is the device, moved; with another serial it is not.
    expect(review(page, [met('EDGE-A', '192.0.2.1', { sshPort: 2202 })]).some((c) => c.kind === 'added')).toBe(false);
    const serials = { nodes: [node('a', 'Switch', '192.0.2.1', { sshPort: 2201, serial: 'FOC0000TESTA' })], edges: [] };
    expect(review(serials, [met('Switch', '192.0.2.1', { sshPort: 2202, serial: 'FOC0000TESTB' })]).some((c) => c.kind === 'added')).toBe(true);
    expect(review(serials, [met('Renamed', '192.0.2.1', { sshPort: 2202, serial: 'FOC0000TESTA' })]).some((c) => c.kind === 'added')).toBe(false);
  });
});

describe('devices handed to Backups', () => {
  const rows = (nodes: TopoNode[]) => diagramTargets(nodes.map(dataOf), [], 'HQ');
  const inventory = { showCommands: 'show inventory' };

  it('are their drawn rows, with the commands and the ports those keep', () => {
    // It keeps a telnet port as well, only a telnet port, or 22 typed.
    for (const over of [{ sshPort: 2222, telnetPort: 2323 }, { telnetPort: 2323 }, { sshPort: 22 }]) {
      const drawn = rows([node('t', 'EDGE-T', '192.0.2.5', { ...over, ...inventory })]);
      const { targets, keys } = withHanded(drawn, [{ address: '192.0.2.5', name: 'EDGE-T', ...(over.sshPort === 2222 ? { sshPort: 2222 } : {}) }], 'HQ');
      expect(targets, JSON.stringify(over)).toEqual(drawn);
      expect(keys).toEqual([drawn[0]!.key]);
    }
  });

  it('are backed up where the run reached them, where the drawing keeps no SSH port', () => {
    const { targets, keys } = withHanded(rows([node('t', 'EDGE-T', '192.0.2.5', { telnetPort: 2323, ...inventory })]), [{ address: '192.0.2.5', name: 'edge-t', sshPort: 2222 }], 'HQ');
    expect(targets.map((x) => [x.name, x.sshPort, x.telnetPort, x.commands])).toEqual([['EDGE-T', 2222, 2323, ['show inventory']]]);
    expect(keys).toEqual([targets[0]!.key]);
    expect(targets[0]!.key).toBe(targetKey(targets[0]!));
  });

  it('are the box on their port where two share the address, and a row of their own where neither is it', () => {
    const drawn = rows([node('a', 'EDGE-A', '192.0.2.1', inventory), node('b', 'EDGE-B', '192.0.2.1', { sshPort: 2202 })]);
    const of = (h: { name: string; sshPort?: number }) => {
      const out = withHanded(drawn, [{ address: '192.0.2.1', ...h }], 'HQ');
      return [out.targets.length, out.targets.find((x) => x.key === out.keys[0])!.name];
    };
    expect(of({ name: 'EDGE-B', sshPort: 2202 })).toEqual([2, 'EDGE-B']);
    expect(of({ name: 'edge-b.example.test', sshPort: 2202 })).toEqual([2, 'EDGE-B']);
    expect(of({ name: 'EDGE-A' })).toEqual([2, 'EDGE-A']);
    expect(of({ name: 'EDGE-C', sshPort: 2203 })).toEqual([3, 'EDGE-C']);
  });
});

describe('a device whose address is typed in the Connect form', () => {
  const draw = (pages: TopoNode[][]) => {
    const base = useStore.getState().doc;
    useStore.setState({ doc: { ...base, activePageId: 'p0', pages: pages.map((nodes, i) => ({ ...base.pages[0]!, id: `p${i}`, name: `p${i}`, nodes, edges: [] })) } });
  };
  it('is found on however many pages it is drawn, with the port it keeps', () => {
    draw([[node('b', 'EDGE-B', '192.0.2.1', { sshPort: 2202 })], [node('b2', 'EDGE-B', '192.0.2.1', { sshPort: 2202 })]]);
    expect(ownPort(drawnDeviceFor('192.0.2.1', undefined, false)?.data)).toBe(2202);
    // One of the drawings alone keeps it: the device does.
    draw([[node('b', 'EDGE-B', '192.0.2.1')], [node('b2', 'EDGE-B', '192.0.2.1', { sshPort: 2202 })]]);
    expect(ownPort(drawnDeviceFor('192.0.2.1', undefined, false)?.data)).toBe(2202);
  });
  it('is none where two boxes answer there, unless the port typed says which', () => {
    draw([[node('a', 'EDGE-A', '192.0.2.1'), node('b', 'EDGE-B', '192.0.2.1', { sshPort: 2202 })]]);
    expect(drawnDeviceFor('192.0.2.1', undefined, false)).toBeUndefined();
    expect(drawnDeviceFor('192.0.2.1', 2202, false)?.id).toBe('b');
    // 22 is the box that keeps none.
    expect(drawnDeviceFor('192.0.2.1', 22, false)?.id).toBe('a');
  });
});

describe('a port typed in the inspector', () => {
  beforeEach(() => {
    const page = (id: string, nodes: TopoNode[]) => ({ ...useStore.getState().doc.pages[0]!, id, name: id, nodes, edges: [] });
    useStore.setState((s) => ({
      doc: { ...s.doc, pages: [page('p1', [node('b', 'EDGE-B', '192.0.2.1'), node('c', 'EDGE-C', '192.0.2.3')]), page('p2', [node('b2', 'EDGE-B', '192.0.2.1')])], activePageId: 'p1' },
      past: [], future: [],
    }));
  });
  const kept = () => useStore.getState().doc.pages.flatMap((p) => p.nodes).map((n) => dataOf(n).sshPort);

  it('is the device’s on every page it is drawn on, one step to undo, and leaves no field behind when emptied', () => {
    vi.useFakeTimers();
    keepDevicePort('b', 'ssh', 2202);
    expect(kept()).toEqual([2202, undefined, 2202]);
    useStore.getState().undo();
    expect(kept()).toEqual([undefined, undefined, undefined]);
    keepDevicePort('b', 'ssh', 2202);
    keepDevicePort('b', 'ssh', undefined);
    expect(Object.keys(dataOf(useStore.getState().doc.pages[0]!.nodes[0]!))).not.toContain('sshPort');
    vi.useRealTimers();
  });
});

describe('every command the page sends about one device', () => {
  const root = resolve(__dirname, '..');
  const files = (dir: string): string[] => readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? files(join(dir, e.name)) : /\.tsx?$/.test(e.name) && !/\.(test|fixture)\./.test(e.name) ? [join(dir, e.name)] : []);

  /** What stands between the brackets of the call that starts at `from`. */
  const argumentsAt = (text: string, from: number): string => {
    let depth = 0;
    for (let i = text.indexOf('(', from); i < text.length; i += 1) {
      if (text[i] === '(') depth += 1;
      if (text[i] === ')' && (depth -= 1) === 0) return text.slice(from, i);
    }
    return '';
  };

  it('is given a port chosen by the rule, and none falls back to the usual one unsaid', () => {
    const calls = /ipc\s*\.(sshOpen|telnetOpen|sshExternal|sshTestCredential|getDeviceInfo|getDeviceLinks|deviceNeighboursLive|tracerouteFromDevice|pingFromDevice|ecmpLegFromDevice|collectionLive|compareCaptureLive)\(/g;
    const seen = new Set<string>();
    const silent: string[] = [];
    for (const file of files(root)) {
      const text = readText(file);
      for (const m of text.matchAll(calls)) {
        seen.add(m[1]!);
        // The comparison is handed the form's whole input, its port in it.
        if (m[1] !== 'compareCaptureLive' && !/port/i.test(argumentsAt(text, m.index))) silent.push(`${file}: ${m[1]}`);
      }
    }
    expect(silent).toEqual([]);
    expect(seen.size).toBe(12);
  });
});
