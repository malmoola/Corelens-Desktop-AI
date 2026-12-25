/**
 * What differs between two readings of one device's tables, in words: its
 * trunks, its spanning tree, its VLANs, its ports and its routes.
 *
 * A second run reads every device again, and the one thing worth knowing of
 * most of them is that nothing in them changed. Of the others it is which
 * trunk lost a VLAN and where the root port went, said on the device it
 * happened on, in the same terms the comparison of two runs uses.
 *
 * Only what both readings say is compared. A table one of them came back
 * without, a trunk whose VLANs one of them did not read, a family of routes
 * one engine does not ask for: none of that is a difference. A reading that
 * was cut short may lack a row, so it takes nothing away, and nothing is new
 * against one. Counters, uptimes and the protocol word of a route neither
 * device nor engine agrees on are left out: they move while nothing has
 * changed. The same change on several ports, trees or routes is said once,
 * with all of them, so that a port-channel and its members are one line and a
 * switch with two hundred VLANs is not two hundred.
 */
import { t } from '../i18n';
import { compressVlans } from './inventory';
import { protocolOf, waysOf } from './routeWords';
import { portKey, shortInterface } from './shortInterface';
import { INVENTORY_TABLES, type DeviceInventory, type InventoryPort } from '../types/domain';

/** The most names a line gives before it counts the rest. */
const NAMES = 6;
/** The most lines one table gives before it counts the rest. */
const LINES = 4;

const listed = (names: readonly string[]): string => (names.length > NAMES ? t('inventoryChange.andMore', { names: names.slice(0, NAMES).join(', '), count: names.length - NAMES }) : names.join(', '));

/** `10,20-22` as its numbers. */
function vlansIn(text: string): Set<number> {
  const out = new Set<number>();
  for (const part of text.split(',')) {
    const [from, to] = part.split('-').map((x) => Number.parseInt(x, 10));
    if (from === undefined || !Number.isInteger(from)) continue;
    for (let v = from; v <= (Number.isInteger(to) ? to! : from) && v <= 4095; v += 1) out.add(v);
  }
  return out;
}

const without = <T,>(all: ReadonlySet<T>, taken: ReadonlySet<T>): T[] => [...all].filter((x) => !taken.has(x));

/** The same change said of several things, once, in the order first met. */
class Said {
  private readonly of = new Map<string, string[]>();
  add(change: string, name: string): void {
    const names = this.of.get(change);
    if (names) names.push(name);
    else this.of.set(change, [name]);
  }
  /** A line for each change, and how many more there were. */
  lines(line: (names: string, change: string, count: number) => string): string[] {
    const all = [...this.of].map(([change, names]) => line(listed(names), change, names.length));
    return all.length > LINES ? [...all.slice(0, LINES), t('inventoryChange.moreLikeIt', { count: all.length - LINES })] : all;
  }
}

/** How far each reading can be trusted to say that something is not there. */
export interface Readings {
  /** The earlier reading was cut short: what it lacks may have been there. */
  earlierInPart?: boolean;
  /** This one was: what it lacks may be there still. */
  nowInPart?: boolean;
}

function trunks(was: readonly InventoryPort[], now: ReadonlyMap<string, InventoryPort>): string[] {
  const said = new Said();
  for (const a of was) {
    const b = now.get(portKey(a.port));
    if (!b || a.trunkVlans === undefined || b.trunkVlans === undefined || a.mode !== 'trunk' || b.mode !== 'trunk' || a.trunkVlans === b.trunkVlans) continue;
    const [had, has] = [vlansIn(a.trunkVlans), vlansIn(b.trunkVlans)];
    const [lost, gained] = [without(had, has), without(has, had)];
    const what = [
      ...(lost.length ? [t('inventoryChange.vlansLost', { count: lost.length, vlans: compressVlans(lost) })] : []),
      ...(gained.length ? [t('inventoryChange.vlansGained', { count: gained.length, vlans: compressVlans(gained) })] : []),
    ];
    if (what.length) said.add(what.join(', '), b.port);
  }
  return said.lines((ports, change, count) => t('inventoryChange.trunk', { count, ports, change }));
}

function spanningTree(was: DeviceInventory, now: DeviceInventory): string[] {
  const said = new Said();
  const before = new Map(was.spanningTree.map((i) => [i.instance.toLowerCase(), i]));
  for (const b of now.spanningTree) {
    const a = before.get(b.instance.toLowerCase());
    if (!a) continue;
    const what: string[] = [];
    if (a.isRoot !== b.isRoot) what.push(t(b.isRoot ? 'inventoryChange.nowRoot' : 'inventoryChange.noLongerRoot'));
    else if (a.rootBridge && b.rootBridge && a.rootBridge.toLowerCase() !== b.rootBridge.toLowerCase()) what.push(t('inventoryChange.rootBridge', { was: a.rootBridge, now: b.rootBridge }));
    if (a.rootPort && b.rootPort && portKey(a.rootPort) !== portKey(b.rootPort)) what.push(t('inventoryChange.rootPort', { was: shortInterface(a.rootPort), now: shortInterface(b.rootPort) }));
    const [held, holds] = [new Set(a.blocked.map((p) => shortInterface(p))), new Set(b.blocked.map((p) => shortInterface(p)))];
    // A port that is the way to the root now forwards: said already.
    const freed = without(held, holds).filter((p) => portKey(p) !== portKey(b.rootPort));
    const blocked = without(holds, held);
    if (blocked.length) what.push(t('inventoryChange.nowBlocks', { ports: listed(blocked) }));
    if (freed.length) what.push(t('inventoryChange.noLongerBlocks', { ports: listed(freed) }));
    if (what.length) said.add(what.join(', '), b.instance);
  }
  return said.lines((instances, change) => t('inventoryChange.spanningTree', { instances, change }));
}

function vlans(was: DeviceInventory, now: DeviceInventory, r: Readings): string[] {
  const [had, has] = [new Map(was.vlans.map((v) => [v.id, v.name])), new Map(now.vlans.map((v) => [v.id, v.name]))];
  const named = (id: number, name: string | undefined) => (name ? `${id} (${name})` : String(id));
  const fresh = r.earlierInPart ? [] : [...has].filter(([id]) => !had.has(id)).map(([id, name]) => named(id, name));
  const gone = r.nowInPart ? [] : [...had].filter(([id]) => !has.has(id)).map(([id, name]) => named(id, name));
  const renamed = [...has].filter(([id, name]) => name && had.get(id) && had.get(id) !== name).map(([id, name]) => t('inventoryChange.vlanRenamed', { vlan: id, was: had.get(id)!, now: name }));
  return [
    ...(gone.length ? [t('inventoryChange.vlanGone', { count: gone.length, vlans: listed(gone) })] : []),
    ...(fresh.length ? [t('inventoryChange.vlanNew', { count: fresh.length, vlans: listed(fresh) })] : []),
    ...renamed.slice(0, LINES),
    ...(renamed.length > LINES ? [t('inventoryChange.moreLikeIt', { count: renamed.length - LINES })] : []),
  ];
}

function ports(was: readonly InventoryPort[], now: ReadonlyMap<string, InventoryPort>, r: Readings): string[] {
  const said = new Said();
  const seen = new Set<string>();
  const differs = <T,>(a: T | undefined, b: T | undefined) => a !== undefined && a !== '' && b !== undefined && b !== '' && a !== b;
  for (const a of was) {
    const key = portKey(a.port);
    seen.add(key);
    const b = now.get(key);
    if (!b) {
      if (!r.nowInPart) said.add(t('inventoryChange.portGone'), a.port);
      continue;
    }
    const what: string[] = [];
    if (differs(a.status, b.status)) what.push(`${a.status} → ${b.status}`);
    // A port's speed is negotiated each time it comes up: it is compared
    // where the port was up, and is up, on both sides.
    else if (a.status === 'connected' && (differs(a.speed, b.speed) || differs(a.duplex, b.duplex))) {
      what.push(`${[a.speed, a.duplex].filter(Boolean).join(' ')} → ${[b.speed, b.duplex].filter(Boolean).join(' ')}`);
    }
    if (differs(a.mode, b.mode)) what.push(t('inventoryChange.mode', { was: t(`inventoryChange.mode.${a.mode!}`), now: t(`inventoryChange.mode.${b.mode!}`) }));
    else if (differs(a.vlan, b.vlan)) what.push(t(b.mode === 'trunk' ? 'inventoryChange.nativeVlan' : 'inventoryChange.accessVlan', { was: a.vlan!, now: b.vlan! }));
    if (differs(a.description, b.description)) what.push(t('inventoryChange.description', { was: a.description!, now: b.description! }));
    if (what.length) said.add(what.join(', '), b.port);
  }
  if (!r.earlierInPart) for (const [key, b] of now) if (!seen.has(key)) said.add(t('inventoryChange.portNew'), b.port);
  return said.lines((names, change, count) => t('inventoryChange.port', { count, ports: names, change }));
}

function routes(was: DeviceInventory, now: DeviceInventory, r: Readings): string[] {
  type Route = { via: Map<string, string>; protocols: Set<string> };
  const by = (inv: DeviceInventory, family: 4 | 6) => {
    const out = new Map<string, Route>();
    for (const x of inv.routes) {
      if (x.family !== family) continue;
      // Equal-cost next hops are one route, however many rows it took.
      const prefix = x.prefix.toLowerCase();
      const at = out.get(prefix) ?? { via: new Map<string, string>(), protocols: new Set<string>() };
      for (const w of waysOf(x)) at.via.set(w.key, w.shown);
      // A table that lists a route it did not select as well has two.
      const protocol = protocolOf(x);
      if (protocol) at.protocols.add(protocol);
      out.set(prefix, at);
    }
    return out;
  };
  const said = new Said();
  const [fresh, gone]: [string[], string[]] = [[], []];
  for (const family of [4, 6] as const) {
    const [had, has] = [by(was, family), by(now, family)];
    if (had.size === 0 || has.size === 0) continue;
    if (!r.nowInPart) for (const p of had.keys()) if (!has.has(p)) gone.push(p);
    for (const [prefix, b] of has) {
      const a = had.get(prefix);
      if (!a) {
        if (!r.earlierInPart) fresh.push(prefix);
        continue;
      }
      const via = (x: Route) => [...x.via.keys()].sort().join(', ');
      const shown = (x: Route) => [...x.via.values()].sort().join(', ');
      if (a.via.size && b.via.size && via(a) !== via(b)) said.add(t('inventoryChange.via', { was: shown(a), now: shown(b) }), prefix);
      else if (a.protocols.size && b.protocols.size && ![...a.protocols].some((p) => b.protocols.has(p))) said.add(`${[...a.protocols].join(', ')} → ${[...b.protocols].join(', ')}`, prefix);
    }
  }
  return [
    ...(gone.length ? [t('inventoryChange.routeGone', { count: gone.length, routes: listed(gone) })] : []),
    ...(fresh.length ? [t('inventoryChange.routeNew', { count: fresh.length, routes: listed(fresh) })] : []),
    ...said.lines((names, change, count) => t('inventoryChange.route', { count, routes: names, change })),
  ];
}

/** What `now` says of a device's tables that `was` said otherwise, a line
 *  for each change; none where nothing in them differs. */
export function inventoryChanges(was: DeviceInventory | undefined, now: DeviceInventory, r: Readings = {}): string[] {
  if (!was) return [];
  // A table kept from an earlier reading was not read this time.
  const both = (k: 'ports' | 'vlans' | 'routes' | 'spanningTree') => was[k].length > 0 && now[k].length > 0 && now.tableAt?.[k] === undefined;
  const at = new Map(now.ports.map((p) => [portKey(p.port), p]));
  // A whole table that is not there any more, or is there now where the
  // device had none, in one line: its rows are not named one by one.
  const named = { ports: 'reconcile.tables.ports', vlans: 'reconcile.tables.vlans', routes: 'reconcile.tables.routes', spanningTree: 'reconcile.tables.spanningTree' } as const;
  const whole = INVENTORY_TABLES.flatMap((k) => {
    const table = t(named[k]);
    const say = { table: table.charAt(0).toUpperCase() + table.slice(1) };
    if (was[k].length > 0 && now[k].length === 0 && now.none?.includes(k)) return [t('inventoryChange.emptied', { ...say, count: was[k].length })];
    if (was[k].length === 0 && was.none?.includes(k) && now[k].length > 0) return [t('inventoryChange.filled', { ...say, count: now[k].length })];
    return [];
  });
  return [
    ...whole,
    ...(both('ports') ? trunks(was.ports, at) : []),
    ...(both('spanningTree') ? spanningTree(was, now) : []),
    ...(both('vlans') ? vlans(was, now, r) : []),
    ...(both('ports') ? ports(was.ports, at, r) : []),
    ...(both('routes') ? routes(was, now, r) : []),
  ];
}
