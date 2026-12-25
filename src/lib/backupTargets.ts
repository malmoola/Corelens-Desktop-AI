/**
 * What a backup can be taken of: the diagram's devices, every page of it.
 *
 * A device's configuration does not care which page it is drawn on — and a
 * device drawn on two pages is still one device, logged in to once and filed
 * once. It is one target by its address and the ports it keeps; what each drawing of it adds (a
 * role, tags, its own commands) is put together.
 *
 * Pure, so the list is tested without a panel.
 */
import { ownPort, USUAL_PORT } from './devicePort';
import { commandsFor, setsFor, type CommandSet } from './commandSets';
import { parseCommandList } from './showCommands';
import { isDevice } from './deviceKind';

export interface DrawnDevice {
  label?: string;
  addresses?: { address: string; isPrimary?: boolean }[];
  showCommands?: string;
  role?: string;
  tags?: string[];
  site?: string;
  sshPort?: number;
  telnetPort?: number;
  /** The page it is drawn on. Two of one name on one page are two devices. */
  page?: string;
}

/** What a device to back up is told apart by: its address, and, where it
 *  keeps ports of its own, those. Two boxes can answer on one address, each
 *  on its own port. */
export function targetKey(d: { address: string; sshPort?: number; telnetPort?: number }): string {
  const ports = [d.sshPort, d.telnetPort];
  return ports.some(Boolean) ? `${d.address.trim()}|${ports.map((p) => p ?? '').join('|')}` : d.address.trim();
}

/** The ports a device keeps, for a target. */
const portsOf = (d: DrawnDevice): { sshPort?: number; telnetPort?: number } => {
  const [ssh, telnet] = [ownPort(d, 'ssh'), ownPort(d, 'telnet')];
  return { ...(ssh ? { sshPort: ssh } : {}), ...(telnet ? { telnetPort: telnet } : {}) };
};

export interface DiagramTarget {
  /** `targetKey` of it. */
  key: string;
  name: string;
  address: string;
  role: string | undefined;
  tags: string[];
  site: string;
  commands: string[];
  /** How many commands are the device's own, not a set's. */
  own: number;
  setNames: string[];
  /** The device's own ports, where it keeps any. */
  sshPort?: number;
  telnetPort?: number;
}

const union = (a: string[], b: string[]) => [...a, ...b.filter((x) => !a.includes(x))];

/** The address a drawing is logged in to at, and what its entry is called. */
const addressOf = (d: DrawnDevice): string => (d.addresses?.find((a) => a.isPrimary)?.address ?? d.addresses?.[0]?.address ?? '').trim();
const nameOf = (d: DrawnDevice): string => d.label ?? 'device';

/**
 * Which device of the diagram a drawing is, by `targetKey`. A drawing that
 * keeps no port is another drawing of the device of its name and address
 * that keeps one, where there is exactly one such and no page shows the two
 * side by side: two on one page are two boxes, and the one without a port
 * is on the usual one.
 */
function deviceKeys(devices: DrawnDevice[]): (d: DrawnDevice) => string {
  const same = (d: DrawnDevice) => JSON.stringify([addressOf(d), nameOf(d)]);
  const keyOf = (d: DrawnDevice) => targetKey({ address: addressOf(d), ...portsOf(d) });
  const by = new Map<string, DrawnDevice[]>();
  for (const d of devices) by.set(same(d), [...(by.get(same(d)) ?? []), d]);
  const joined = new Map<string, string>();
  for (const [name, all] of by) {
    const plain = all.filter((d) => keyOf(d) === addressOf(d));
    const ported = all.filter((d) => keyOf(d) !== addressOf(d));
    const beside = plain.some((d) => d.page !== undefined && ported.some((x) => x.page === d.page));
    if (!beside && new Set(ported.map(keyOf)).size === 1) joined.set(name, keyOf(ported[0]!));
  }
  return (d) => (keyOf(d) === addressOf(d) ? (joined.get(same(d)) ?? keyOf(d)) : keyOf(d));
}

export function diagramTargets(devices: DrawnDevice[], sets: CommandSet[], projectSite: string): DiagramTarget[] {
  const byKey = new Map<string, DiagramTarget>();
  const keyOf = deviceKeys(devices);
  for (const data of devices) {
    const address = addressOf(data);
    if (!address) continue;
    const key = keyOf(data);
    const one: DiagramTarget = {
      key,
      ...portsOf(data),
      name: nameOf(data),
      address,
      // What command sets and collection groups match on.
      role: data.role,
      tags: data.tags ?? [],
      // The device's own Site, else the project's, for `{site}`.
      site: data.site?.trim() || projectSite,
      // Matching sets first, then the device's own list.
      commands: commandsFor(sets, data),
      own: parseCommandList(data.showCommands).length,
      setNames: setsFor(sets, data).map((s) => s.name || 'unnamed set'),
    };
    const had = byKey.get(key);
    if (!had) {
      byKey.set(key, one);
      continue;
    }
    // The same device drawn again: one target, with what this drawing adds,
    // its ports where the first does not carry them.
    Object.assign(had, portsOf(data));
    const ownBefore = had.commands.length;
    had.commands = union(had.commands, one.commands);
    had.own += had.commands.length - ownBefore;
    had.tags = union(had.tags, one.tags);
    had.setNames = union(had.setNames, one.setNames);
    had.role = had.role ?? one.role;
  }
  return [...byKey.values()];
}

/** A device handed to the Backups tab from elsewhere. */
export type HandedTarget = { address: string; name: string; sshPort?: number; telnetPort?: number };

/**
 * The list with the devices handed over in it, and the key of each of those
 * in the order they were handed over, for ticking them.
 *
 * One that is drawn is its drawn row, which knows its commands, its site and
 * the ports it keeps: the row of its ports, else the one that answers on its
 * SSH port at that address (none is 22), its own name first, else the one of
 * its name that keeps no port, which is then backed up where the run
 * reached it. Any other has no entry on the diagram and so no commands of
 * its own: only the list for every device applies to it.
 */
export function withHanded(drawn: DiagramTarget[], handed: HandedTarget[], projectSite: string): { targets: DiagramTarget[]; keys: string[] } {
  const targets = drawn.map((x) => ({ ...x }));
  const called = (x: { name: string }) => x.name.trim().toLowerCase();
  const ssh = (x: { sshPort?: number }) => x.sshPort ?? USUAL_PORT.ssh;
  const at: DiagramTarget[] = [];
  for (const h of handed) {
    const address = h.address.trim();
    if (!address) continue;
    const there = targets.filter((x) => x.address === address);
    const named = there.filter((x) => called(x) === called(h));
    let row =
      named.find((x) => x.key === targetKey(h)) ??
      there.find((x) => x.key === targetKey(h)) ??
      named.find((x) => ssh(x) === ssh(h)) ??
      there.find((x) => ssh(x) === ssh(h));
    if (!row) {
      row = named.find((x) => x.sshPort === undefined);
      if (row) row.sshPort = h.sshPort;
    }
    if (!row) {
      row = { ...h, address, key: '', role: undefined, tags: [], commands: [], own: 0, setNames: [], site: projectSite };
      targets.push(row);
    }
    row.key = targetKey(row);
    at.push(row);
  }
  return { targets, keys: at.map((x) => x.key) };
}

/**
 * The devices of a selection on the diagram, as the Backups tab is handed
 * them: each device with an address, once by its address. Notes, shapes and
 * a device with no address have nothing to back up and are left out.
 */
export function selectionTargets(
  nodes: { type?: string; data: unknown }[],
): HandedTarget[] {
  const out: HandedTarget[] = [];
  for (const n of nodes) {
    if (!isDevice(n)) continue;
    const d = n.data as DrawnDevice;
    const address = (d.addresses?.find((a) => a.isPrimary)?.address ?? d.addresses?.[0]?.address ?? '').trim();
    const one = { address, name: d.label ?? 'device', ...portsOf(d) };
    if (!address || out.some((x) => targetKey(x) === targetKey(one))) continue;
    out.push(one);
  }
  return out;
}

/**
 * Whether a selection holds a device that cannot be backed up for want of
 * an address: what "the N with an address" is said for. Two drawings of one
 * device share an address and make one backup, which leaves nothing out;
 * and a zone, a box or a line of text is drawn as a device and is none.
 */
export function selectionLacksAddress(nodes: { type?: string; data: unknown }[]): boolean {
  return nodes.some((n) => {
    if (!isDevice(n)) return false;
    const d = n.data as DrawnDevice;
    return !(d.addresses?.find((a) => a.isPrimary)?.address ?? d.addresses?.[0]?.address ?? '').trim();
  });
}

/**
 * Whether a device to back up is one a filter typed over the list shows.
 * Every word must be found, each anywhere in the device's name, address,
 * role, tags or site, without regard to case; an empty filter shows all.
 */
export function matchesTarget(
  target: Pick<DiagramTarget, 'name' | 'address' | 'role' | 'tags' | 'site'>,
  query: string,
): boolean {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return true;
  const text = [target.name, target.address, target.role ?? '', target.site, ...target.tags].join('\n').toLowerCase();
  return words.every((w) => text.includes(w));
}
