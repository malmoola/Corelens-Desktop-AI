/**
 * Colouring a diagram by something other than health.
 *
 * Health is what the app is for and is the right default. It is not the only
 * question anyone asks of a diagram. "Which of these are on the management
 * VLAN", "which building is this in", "which of these did we touch on
 * Saturday" — those are answered by colour on a network diagram and cannot be
 * answered by a general drawing tool at all, because it does not know what an
 * address is.
 *
 * The colours are assigned from the key itself rather than from the order
 * things happen to be in, so the same subnet is the same colour every time the
 * project is opened, and adding a device does not repaint the diagram.
 */
import type { TopoNode } from '../state/store';
import { SHAPE_DEVICE_TYPES, type DeviceNodeData, type DeviceType } from '../types/domain';
import { GROUP_WHEEL_DARK, GROUP_WHEEL_LIGHT, KIND_COLOURS_DARK, KIND_COLOURS_LIGHT, type Ground } from '../theme';
import { subnetOf } from './subnetGroups';
import { releaseOf } from './release';
import { isDevice } from './deviceKind';

export type ColourBy = 'health' | 'role' | 'subnet' | 'tag' | 'vlan' | 'site' | 'vendor' | 'model' | 'version';

/** Every way of colouring, in the order the canvas menu offers them. */
export const COLOUR_BY: readonly ColourBy[] = ['health', 'role', 'subnet', 'tag', 'vlan', 'site', 'vendor', 'model', 'version'];

/** A field's text, or null where it is empty. */
const text = (v: string | undefined) => v?.trim() || null;


/** What a device is being grouped by, or null when it has no answer.
 *
 *  Takes the node's data rather than the node, because a node component
 *  already has its own data as a prop. Looking the node back up in the store
 *  made every device search the whole diagram on every change — quadratic in
 *  the number of devices, on a canvas whose whole job is to hold a lot of
 *  them. */
export function keyForData(d: DeviceNodeData, by: ColourBy): string | null {
  switch (by) {
    case 'role':
      // What a device is. A section, a box or a line of text is drawn about
      // the devices and is none.
      return d.deviceType && !SHAPE_DEVICE_TYPES.has(d.deviceType) ? d.deviceType : null;
    case 'subnet': {
      const address =
        d.addresses?.find((a) => a.isPrimary)?.address ?? d.addresses?.[0]?.address ?? '';
      return address ? subnetOf(address) : null;
    }
    case 'vlan':
      // The access VLAN a switch learned this device on. A device with none
      // — a switch that trunks many, or one found over a discovery protocol
      // — is left uncoloured rather than lumped into one shade.
      return d.vlan ? `VLAN ${d.vlan}` : null;
    case 'tag': {
      // The first tag the crawler did not write. Those say how a device was
      // found, not what it is or where, and would colour the whole diagram
      // one shade.
      const own = (d.tags ?? []).filter(
        (t) => !['discovered', 'seen-only', 'attached'].includes(t),
      );
      return own[0] ?? null;
    }
    case 'site':
      return text(d.site);
    case 'vendor':
      return text(d.vendor);
    case 'model': {
      // With its vendor where known: two vendors may use one model name.
      const model = text(d.model);
      return model ? [text(d.vendor), model].filter(Boolean).join(' ') : null;
    }
    case 'version': {
      // The release within its vendor and model, so one release number on
      // two models is two groups, and a code-upgrade plan reads by model.
      const release = releaseOf(d.osVersion ?? '');
      return release ? [text(d.vendor), text(d.model), release].filter(Boolean).join(' ') : null;
    }
    default:
      return null;
  }
}

export function keyFor(node: TopoNode, by: ColourBy): string | null {
  if (!isDevice(node)) return null;
  return keyForData(node.data as DeviceNodeData, by);
}

/** A small, stable hash. The same key gives the same colour every session. */
function hash(key: string): number {
  let h = 2166136261;
  for (let i = 0; i < key.length; i += 1) {
    h ^= key.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return Math.abs(h);
}

/**
 * The colour for a key.
 *
 * Assigned from the key rather than from where it happens to sit in a list, so
 * adding one device does not repaint every other one — which would make the
 * colours meaningless as a memory aid.
 */
export function colourForKey(key: string, ground: Ground): string {
  const wheel = ground === 'light' ? GROUP_WHEEL_LIGHT : GROUP_WHEEL_DARK;
  return wheel[hash(key) % wheel.length]!;
}

/** The kinds of device, each with a colour of its own at the same place in
 *  `KIND_COLOURS_*`. A new kind goes at the end: one put in between would
 *  repaint those after it. */
export const DEVICE_KINDS: readonly DeviceType[] = [
  'firewall', 'router', 'core-switch', 'distribution-switch', 'l2-switch', 'l3-switch', 'access-switch',
  'wireless-controller', 'access-point', 'server', 'vm-host', 'vm', 'endpoint', 'ip-phone', 'printer', 'camera',
  'storage', 'load-balancer', 'waf', 'internet', 'vpn', 'blade-chassis', 'private-cloud', 'site', 'mpls-cloud',
  'rack', 'patch-panel', 'pdu', 'ups', 'application', 'database', 'generic', 'custom-image',
];

/**
 * The colour a device's group is drawn in, by what the page is coloured by.
 *
 * The kinds of device are a list known beforehand, so each has a colour of
 * its own: a hash put four of sixteen on one. The other groups are whatever
 * the project holds, and their colour comes from the name.
 */
export function groupColour(by: ColourBy, key: string, ground: Ground): string {
  if (by === 'role') {
    const own = (ground === 'light' ? KIND_COLOURS_LIGHT : KIND_COLOURS_DARK)[DEVICE_KINDS.indexOf(key as DeviceType)];
    if (own) return own;
  }
  return colourForKey(key, ground);
}

/**
 * Every key on the diagram, in a stable order, with its colour — for a legend.
 *
 * Sorted by name rather than by appearance, because a legend that reorders
 * itself when a device is added is a legend nobody trusts. `nameOf` is how a
 * key is written, where it is not already in a person's words.
 */
export function legendFor(
  nodes: TopoNode[],
  by: ColourBy,
  ground: Ground,
  nameOf: (key: string) => string = (key) => key,
): { key: string; name: string; colour: string; count: number }[] {
  if (by === 'health') return [];
  const counts = new Map<string, number>();
  for (const n of nodes) {
    const key = keyFor(n, by);
    if (!key) continue;
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return [...counts.entries()]
    .map(([key, count]) => ({ key, name: nameOf(key), colour: groupColour(by, key, ground), count }))
    .sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
}
