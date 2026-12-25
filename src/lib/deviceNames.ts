/**
 * Which device a name means, over the whole document.
 *
 * A device can be drawn on several pages. Its drawings are one device: the
 * same name on different pages, with a hostname and a primary address that
 * agree wherever both drawings carry one. Two things of one name on one
 * page, or with addresses or SSH ports that differ, are two.
 *
 * A device is named the way a person would name it: its label, hostname,
 * DNS name, the hostname its prompt showed, any of its addresses or its id;
 * a hostname with its domain or without. The assistant's tools resolve
 * names by this same rule on the saved project, and both read one file of
 * cases (`src-tauri/fixtures/device-names.json`) so the two cannot drift.
 *
 * Pure: a document in, nothing changed.
 */
import { ownPort } from './devicePort';
import type { ProjectDocument, TopoNode } from '../state/store';
import type { DeviceNodeData } from '../types/domain';

/** One drawing of a device: the node and the page it is on. */
export interface Drawing {
  node: TopoNode;
  pageId: string;
  pageName: string;
}

/** A device and every drawing of it, in page order. */
export interface KnownDevice {
  drawings: Drawing[];
}

const dataOf = (n: TopoNode) => n.data as DeviceNodeData;
const lower = (s: string | null | undefined) => (s ?? '').trim().toLowerCase();

/** A device's addresses, the primary first. */
function addressesOf(n: TopoNode): string[] {
  const all = (dataOf(n).addresses ?? []).filter((a) => a.address?.trim());
  return [...all.filter((a) => a.isPrimary), ...all.filter((a) => !a.isPrimary)].map((a) => a.address.trim());
}

/** The name, the hostname, the address, and the SSH port a drawing keeps:
 *  two boxes can answer on one address, each on its own port. */
type Identity = [string, string, string, string];

function identityOf(n: TopoNode): Identity {
  return [lower(dataOf(n).label), lower(dataOf(n).hostname), (addressesOf(n)[0] ?? '').toLowerCase(), String(ownPort(dataOf(n)) ?? '')];
}

function agree(a: Identity, b: Identity): boolean {
  const fits = (x: string, y: string) => !x || !y || x === y;
  return a[0] !== '' && a[0] === b[0] && fits(a[1], b[1]) && fits(a[2], b[2]) && fits(a[3], b[3]);
}

/**
 * Every device of the document, each with all of its drawings.
 *
 * Of two boxes of one name behind one address, a drawing that keeps no port
 * is the one on the usual port: where its page shows the box that keeps a
 * port as well, it is not taken for another drawing of that one.
 */
export function knownDevices(doc: ProjectDocument): KnownDevice[] {
  const ported = new Map<string, Identity[]>();
  for (const page of doc.pages) {
    for (const node of page.nodes) {
      if (node.type !== 'device') continue;
      const id = identityOf(node);
      if (id[3]) ported.set(`${page.id}|${id[0]}`, [...(ported.get(`${page.id}|${id[0]}`) ?? []), id]);
    }
  }
  const beside = (pageId: string, id: Identity, port: string) =>
    (ported.get(`${pageId}|${id[0]}`) ?? []).some((x) => x[3] === port && agree(x, [id[0], id[1], id[2], port]));
  const one = (aPage: string, a: Identity, bPage: string, b: Identity) =>
    agree(a, b) && (a[3] === b[3] || ((a[3] !== '' || !beside(aPage, a, b[3])) && (b[3] !== '' || !beside(bPage, b, a[3]))));
  const groups: { device: KnownDevice; identities: Identity[] }[] = [];
  const byName = new Map<string, number[]>();
  for (const page of doc.pages) {
    for (const node of page.nodes) {
      if (node.type !== 'device') continue;
      const id = identityOf(node);
      const drawing: Drawing = { node, pageId: page.id, pageName: page.name };
      const joined = (byName.get(id[0]) ?? []).find((g) =>
        groups[g]!.device.drawings.every((d, i) => d.pageId !== page.id && one(d.pageId, groups[g]!.identities[i]!, page.id, id)),
      );
      if (joined !== undefined) {
        groups[joined]!.device.drawings.push(drawing);
        groups[joined]!.identities.push(id);
      } else {
        groups.push({ device: { drawings: [drawing] }, identities: [id] });
        byName.set(id[0], [...(byName.get(id[0]) ?? []), groups.length - 1]);
      }
    }
  }
  return groups.map((g) => g.device);
}

/** How much a drawing knows: a saved login, then what discovery read, then
 *  an address. */
function knows(n: TopoNode): number {
  const d = dataOf(n);
  return (d.sshCredentialId ? 4 : 0) + (d.inventory ? 2 : 0) + (addressesOf(n).length ? 1 : 0);
}

/** The drawing that stands for a device: the one that knows most, the
 *  first in page order among equals. */
export function preferredDrawing(device: KnownDevice): Drawing {
  let best = device.drawings[0]!;
  for (const d of device.drawings) if (knows(d.node) > knows(best.node)) best = d;
  return best;
}

/** The drawing of a device on one page, if it is drawn there. */
export function drawingOn(device: KnownDevice, pageId: string): Drawing | undefined {
  return device.drawings.find((d) => d.pageId === pageId);
}

/** Every name a drawing goes by. */
function namesOf(n: TopoNode): string[] {
  const d = dataOf(n);
  const fromPrompt = (d.evidence as Record<string, { detail?: string | null }> | undefined)?.hostname?.detail;
  return [d.label, d.hostname, d.dnsName, fromPrompt].map((x) => (x ?? '').trim()).filter(Boolean);
}

const IPV4 = /^\d{1,3}(\.\d{1,3}){3}$/;
/** Whether text reads as an IP address, of either family. */
export function looksLikeIp(text: string): boolean {
  const t = text.trim();
  if (IPV4.test(t)) return t.split('.').every((p) => Number(p) <= 255);
  return t.includes(':') && /^[0-9a-f:.]+$/i.test(t) && t.split(':').length >= 3;
}

const short = (name: string) => name.split('.')[0] ?? name;

export type Resolved =
  | { kind: 'one'; device: KnownDevice }
  | { kind: 'none' }
  | { kind: 'many'; devices: KnownDevice[] };

/** The device a name means among `devices`, or that there is not exactly one. */
export function resolveDevice(devices: readonly KnownDevice[], name: string): Resolved {
  const wanted = name.trim();
  if (!wanted) return { kind: 'none' };
  const low = wanted.toLowerCase();
  const exact = (n: TopoNode) =>
    n.id === wanted || namesOf(n).some((x) => x.toLowerCase() === low) || addressesOf(n).some((a) => a.toLowerCase() === low);
  let found = devices.filter((d) => d.drawings.some((x) => exact(x.node)));
  // Then a hostname with its domain or without, when no name was exact.
  // An address is never shortened.
  if (found.length === 0 && !looksLikeIp(wanted)) {
    const s = short(low);
    const loose = (n: TopoNode) =>
      namesOf(n).some((x) => (x.includes('.') || wanted.includes('.')) && !looksLikeIp(x) && short(x.toLowerCase()) === s);
    found = devices.filter((d) => d.drawings.some((x) => loose(x.node)));
  }
  if (found.length === 1) return { kind: 'one', device: found[0]! };
  return found.length === 0 ? { kind: 'none' } : { kind: 'many', devices: found };
}

/** The device a node is a drawing of. */
export function deviceOfNode(devices: readonly KnownDevice[], nodeId: string): KnownDevice | undefined {
  return devices.find((d) => d.drawings.some((x) => x.node.id === nodeId));
}

/** A MAC address as twelve lower-case hex digits, or nothing. */
export function macDigits(mac: string | null | undefined): string {
  const hex = (mac ?? '').replace(/[^0-9a-f]/gi, '').toLowerCase();
  return hex.length === 12 ? hex : '';
}
