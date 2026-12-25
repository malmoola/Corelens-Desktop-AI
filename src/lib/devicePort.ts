/**
 * The port a device is logged in to on: one rule, in one place.
 *
 * A port typed for this one action first, else the device's own (kept with
 * it in the document), else the one a run logged in to it on, else the
 * protocol's own. Everything on the page that logs in to a drawn device
 * asks here; what is handed to the backend is the typed port or the
 * device's own, or none, and the backend adds the last two by the same
 * rule (`src-tauri/src/device_port.rs`).
 */
import { collectionRunOf } from './collectedPath';
import { ipc, type CollectionRunSummary } from './ipc';
import { typedPort } from './typedPort';
import type { DeviceNodeData } from '../types/domain';
import { standsForDevice } from './deviceKind';

export type LoginOver = 'ssh' | 'telnet';

/** What each protocol answers on unless something says otherwise. */
export const USUAL_PORT: Record<LoginOver, number> = { ssh: 22, telnet: 23 };

const isPort = (p: unknown): p is number => typeof p === 'number' && Number.isInteger(p) && p >= 1 && p <= 65_535;

/** The port the device keeps for itself, where it keeps one. */
export function ownPort(d: Partial<Pick<DeviceNodeData, 'sshPort' | 'telnetPort'>> | null | undefined, over: LoginOver = 'ssh'): number | undefined {
  const p = over === 'ssh' ? d?.sshPort : d?.telnetPort;
  return isPort(p) ? p : undefined;
}

/** The rule: the first of these that is a port, or none (the protocol's own). */
export function loginPort(typed: number | null | undefined, own: number | null | undefined, run?: number | null): number | undefined {
  return [typed, own, run].find(isPort);
}

/**
 * What a port typed on a device is kept as: nothing where it is the usual
 * one, so a device that answers there is written as it always was. The
 * usual one is kept only where a run logged in to the device elsewhere and
 * a person says otherwise: left out, that run's port would be dialled.
 */
export function keptPort(typed: number | null, over: LoginOver, run?: number | null): number | undefined {
  if (!isPort(typed)) return undefined;
  if (typed !== USUAL_PORT[over]) return typed;
  return isPort(run) && run !== typed ? typed : undefined;
}

/** An address and the port on it as a person reads it: the address alone
 *  where the port is SSH's own or none is known. */
export function placeText(address: string, port?: number | null): string {
  if (!isPort(port) || port === USUAL_PORT.ssh) return address;
  return address.includes(':') ? `[${address}]:${port}` : `${address}:${port}`;
}

const addressesOf = (d: Partial<DeviceNodeData>): string[] => (d.addresses ?? []).map((a) => (a.address ?? '').trim().split('/')[0]!.trim().toLowerCase()).filter(Boolean);

type Drawn = { id: string; type?: string; data: unknown };

/** The drawn devices that list `address`. */
export function drawnAt(nodes: readonly Drawn[], address: string): Drawn[] {
  const wanted = address.trim().toLowerCase();
  return wanted ? nodes.filter((n) => standsForDevice(n) && addressesOf((n.data ?? {}) as Partial<DeviceNodeData>).includes(wanted)) : [];
}

/**
 * The own port of the drawn device a run knows as `name` at `address`: of
 * the devices drawn there, where they do not agree on one, the one of that
 * name. Two boxes can answer on one address at two ports.
 */
export function drawnPortAt(nodes: readonly Drawn[], address: string, name: string, over: LoginOver = 'ssh'): number | undefined {
  const there = drawnAt(nodes, address);
  const ports = (list: Drawn[]) => new Set(list.map((n) => ownPort(n.data as DeviceNodeData, over)));
  if (ports(there).size > 1) {
    const called = (x: unknown) => String(x ?? '').trim().toLowerCase();
    const named = there.filter((n) => {
      const d = n.data as DeviceNodeData;
      return called(name) !== '' && [d.label, d.hostname, d.dnsName].some((x) => called(x) === called(name));
    });
    const own = [...ports(named)].filter((p) => p !== undefined);
    return own.length === 1 ? own[0] : undefined;
  }
  return [...ports(there)][0];
}

/** The SSH port a crawl run's devices were reached on: the port of the
 *  collection run it was built from, where it was built from one that
 *  kept what it was pointed at. */
export function portOfRun(crawlRunId: string, collections: readonly CollectionRunSummary[], seed?: string | null): number | null {
  // The collection run it was built from: its seed names it, and so does its id.
  const id = collectionRunOf(seed) ?? (crawlRunId.startsWith('topo-') ? crawlRunId.slice('topo-'.length) : null);
  const port = id ? collections.find((c) => c.id === id)?.scope?.port : undefined;
  return typeof port === 'number' && port > 0 ? port : null;
}

/**
 * The SSH port offered for a trace from one of a run's devices, and where
 * it is from. The run's own, where the run kept what it was pointed at: a
 * run reaches every one of its devices on one port. A run that kept none
 * (a classic crawl, captures imported, a run of an earlier version) was
 * started from Discover's form, which the project keeps: its port is the
 * likeliest one, and is offered saying so. None where neither names one
 * other than 22.
 */
export function portForDevices(
  crawlRunId: string,
  collections: readonly CollectionRunSummary[],
  formPort: string | number | null | undefined,
  seed?: string | null,
): { port: number; from: 'run' | 'form' } | null {
  const ofRun = portOfRun(crawlRunId, collections, seed);
  if (ofRun !== null) return { port: ofRun, from: 'run' };
  const kept = typeof formPort === 'string' ? Number(formPort.trim() || NaN) : formPort;
  return typeof kept === 'number' && Number.isInteger(kept) && kept >= 1 && kept <= 65535 && kept !== 22 ? { port: kept, from: 'form' } : null;
}

/**
 * The port offered for one device of a run: its own where it is drawn with
 * one, else the port the run says it logged in to that very device on, else
 * what the whole run offers.
 */
export function offeredPort(
  nodes: readonly Drawn[],
  device: { address: string; name: string; sshPort?: number | null } | null,
  run: ReturnType<typeof portForDevices>,
): { port: number; from: 'device' | 'run' | 'form' } | null {
  const own = device ? drawnPortAt(nodes, device.address, device.name) : undefined;
  if (own !== undefined) return { port: own, from: 'device' };
  if (device && isPort(device.sshPort)) return { port: device.sshPort, from: 'run' };
  return run;
}

/** The port to dial: one typed, else the one offered, else none (the
 *  default, 22). `bad` for a typed port that is no port. */
export function sshPortFor(typed: string, offered: number | null): number | null | 'bad' {
  const s = typed.trim();
  if (!s) return offered;
  return typedPort(s) ?? 'bad';
}

/**
 * The port Discover's form holds, where the project's newest run kept no
 * port of its own (a classic crawl of an earlier version, captures
 * imported): a guess for a device no run says anything of. Read when it is
 * asked: a run may have ended since.
 */
async function formPortNow(projectId: string): Promise<number | null> {
  const newest = (await ipc.listCrawlRuns(projectId).catch(() => []))[0];
  if (!newest) return null;
  const [collections, formPort] = await Promise.all([
    ipc.listCollectionRuns(projectId).catch(() => []),
    ipc.getSettings().then((st) => st.scanPort, () => undefined),
  ]);
  const offered = portForDevices(newest.id, collections, formPort, newest.seed);
  return offered?.from === 'form' ? offered.port : null;
}

/**
 * The port for something asked of the drawn device `nodeId`, dialled at
 * `address`: its own, else the one a run last logged in to that very device
 * on, which is never the port a run of other devices was pointed at. Only
 * where no run says anything of it, the form's as a guess, and not where
 * another device drawn at the address keeps a port of its own. None is 22.
 */
export async function drawnDevicePort(projectId: string, nodes: readonly Drawn[], nodeId: string, address: string): Promise<number | undefined> {
  const own = ownPort(nodes.find((n) => n.id === nodeId)?.data as DeviceNodeData | undefined);
  if (own !== undefined) return own;
  const run = await ipc.deviceRunPort(projectId, address, false, nodeId).catch(() => null);
  if (isPort(run)) return run;
  if (drawnAt(nodes, address).some((n) => n.id !== nodeId && ownPort(n.data as DeviceNodeData) !== undefined)) return undefined;
  return loginPort(null, null, await formPortNow(projectId));
}
