/**
 * What on a page is a device, and what is a shape drawn about the diagram.
 *
 * A section, a VLAN boundary, a box, a circle, a cloud, a callout and a
 * line of text are kept as nodes of the device kind, because they are drawn,
 * moved and styled the same way. They are not devices: there is nothing to
 * open a session on, back up, look for or ask about its neighbours, and one
 * is not a device that "has not been checked". Each place that counted or
 * listed devices asked only for the node kind, so a section drawn round a
 * few switches was one more device in the top bar, on the project's card
 * and in an export, and its inspector offered SSH.
 *
 * One rule, read everywhere a device is counted, listed or acted on.
 */
import { SHAPE_DEVICE_TYPES } from '../types/domain';

interface Drawn {
  type?: string;
  data?: unknown;
}

const classOf = (n: Drawn): string | undefined => (n.data as { deviceType?: string } | null | undefined)?.deviceType;

/** A shape drawn about the diagram, a section and a boundary among them. */
export function isShape(n: Drawn): boolean {
  const cls = classOf(n);
  return n.type === 'device' && cls !== undefined && SHAPE_DEVICE_TYPES.has(cls);
}

/** A device: what "N devices" counts, and what the device actions are for. */
export function isDevice(n: Drawn): boolean {
  return n.type === 'device' && !isShape(n);
}

/** A section or one of the boundaries: it holds devices and is none. */
export function isContainer(n: Drawn): boolean {
  return n.type === 'device' && classOf(n) === 'zone';
}

/**
 * What a sighting of a device may be recognised as: every device, and a
 * shape that holds what only a reading of a device gives. A router a
 * discovery drew and somebody then set to Cloud is that router still, and
 * the next run has to find it rather than draw it a second time. A shape
 * that merely says a name or an address is not: a person may type anything.
 *
 * For matching only. It is drawn, counted and listed as the shape it is.
 */
export function standsForDevice(n: Drawn): boolean {
  if (!isShape(n)) return isDevice(n);
  const d = (n.data ?? {}) as { tags?: string[]; discoveredVia?: string; mac?: string; chassisMac?: string; serial?: string; hostname?: string };
  return Boolean(d.tags?.includes('discovered')) || [d.discoveredVia, d.mac, d.chassisMac, d.serial, d.hostname].some((x) => Boolean(x?.trim()));
}

/** What a shape is called where a sentence names one, as the assistant's
 *  tools name it. */
export function shapeWord(n: Drawn): string {
  const cls = classOf(n) ?? '';
  return ({ zone: 'section', rounded: 'rounded box', rectangle: 'box' } as Record<string, string>)[cls] ?? cls;
}

/** The ids of everything a check has been put on. */
export function checkedIds(probes: readonly { objectId: string }[]): Set<string> {
  return new Set(probes.map((p) => p.objectId));
}

/**
 * Whether a thing is counted by its health. Every device is, checked or
 * not. A shape is only once a check has been put on it, by that check's
 * result: with none it is not something "not checked".
 */
export function countedByHealth(n: Drawn & { id: string }, checked: ReadonlySet<string>): boolean {
  return isDevice(n) || (isShape(n) && checked.has(n.id));
}

/**
 * What the racks list: every device, and a shape only if somebody already
 * gave it a place in a rack, which is then kept.
 */
export function listedForRacks(n: Drawn): boolean {
  return isDevice(n) || (isShape(n) && Boolean((n.data as { rack?: string }).rack?.trim()));
}
