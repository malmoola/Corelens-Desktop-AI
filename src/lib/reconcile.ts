/**
 * Reconciling a crawl with the diagram: what the crawl would change,
 * one item at a time, each accepted or rejected before anything happens.
 *
 * A crawl used to write straight into the diagram — new devices and links
 * added, known ones updated. That is right for additions and wrong for
 * anything that takes something away: a switch that did not answer this week
 * is not a switch that was removed, and a host now seen on a different port may
 * be a laptop on a desk or a cable someone moved by mistake. So:
 *
 * - **Added** devices and links, and **changed** devices, are proposed ticked.
 * - A device's own **location** (SNMP sysLocation) is proposed *unticked* as
 *   its rack: free text somebody typed on the device, which may name a room,
 *   a building or nothing useful, so it is never set unless someone ticks it.
 * - A device's **main address** — the one its checks and logins use — is not
 *   moved because a run names another of its addresses as the one to use.
 *   The other is offered, unticked; where the old one is no longer the
 *   device's, the row of the device says that it changes. The port a run
 *   logged in on is one of the address it dialled, and goes with it: both
 *   are taken or neither.
 * - **Removed** — a device a previous crawl drew, inside this run's subnets,
 *   that none of the devices it is cabled to reports any more; a discovered
 *   link between two devices this run read that neither reported — and
 *   **moved** — a host now learned on a different switch port — are proposed
 *   *unticked*. Nothing is deleted or re-cabled unless someone ticks it.
 *
 * What a run did not read is not evidence. A run that was stopped offers no
 * removal at all. One that ran to its end speaks only for the devices it
 * read to their end: a drawn device is gone where every device it was cabled
 * to was read and none names it (or is itself gone), never because the run
 * was pointed elsewhere, was refused or did not get that far. One that names
 * no neighbour at all may speak neither CDP nor LLDP, and is no word of what
 * is gone. And a host has moved only where the switch it was drawn on was
 * read and no longer has it, or, where it was drawn on a device nobody logs
 * in to, the one whose table lists what is behind it.
 *
 * A run opened again after a later one read the same devices says how they
 * were, not what has changed: such a device is offered unticked, as an
 * earlier reading, with both dates, and so is a link between two of them;
 * and nothing is gone or has moved on its word.
 *
 * The report above the review ("what changed since the diagram was drawn")
 * tells these same changes before anything is pressed, so the two cannot
 * say different things of one crawl. For it, a change says which drawn
 * device or link it is about (`at`), and which changes are the review's
 * and no finding (`aside`). With no subnet limit nothing is proposed for
 * removal, and what was not found is still told to the report where it
 * asks (`tellNotFound`), marked `reportOnly` so it never reaches the review.
 *
 * Pure: it reads a page and a built topology and returns changes; `applyChanges`
 * turns the accepted ones into the page's new nodes and links.
 */
import { DEVICE_LABEL } from '../components/icons';
import { t } from '../i18n';
import { ownPort, USUAL_PORT } from './devicePort';
import { partNotes } from './incomplete';
import { inventoryChanges } from './inventoryChanges';
import { runName } from './runName';
import { edgeSignature, identitiesOfNode, identity, readBefore, type BuiltTopology, type LoginPorts } from './topology';
import type { CrawledDevice } from './ipc';
import { devicesWithACable, isCableLink } from './managedLine';
import { namedBy } from './neighbourKinds';
import { isBundle } from './sameLink';
import type { TopoEdge, TopoNode } from '../state/store';
import { INVENTORY_TABLES, type DeviceInventory, type DeviceNodeData, type LinkData } from '../types/domain';

export type ChangeKind = 'added' | 'changed' | 'removed' | 'moved';

/** Whether a reading is the one a device already holds: the same tables,
 *  read at the same time. */
function sameReading(next: DeviceInventory, had: DeviceInventory | undefined): boolean {
  return had !== undefined && next.collectedAt === had.collectedAt && JSON.stringify(next) === JSON.stringify(had);
}

/** Which tables a reading brought, as the review says it: only the ones it
 *  holds, so a run that read a device's routes does not say it read its
 *  ports and spanning tree. */
function readAgain(inv: DeviceInventory): string {
  const named = { ports: t('reconcile.tables.ports'), vlans: t('reconcile.tables.vlans'), routes: t('reconcile.tables.routes'), spanningTree: t('reconcile.tables.spanningTree') };
  const listed = (names: string[]): string => (names.length > 1 ? `${names.slice(0, -1).join(', ')}${t('reconcile.tables.and')}${names.at(-1)}` : (names[0] ?? ''));
  // A table the reading came back without, which stays as an earlier run
  // read it, was not read again: it is named as kept.
  const kept = INVENTORY_TABLES.filter((k) => inv[k].length > 0 && inv.tableAt?.[k] !== undefined).map((k) => named[k]);
  const held = INVENTORY_TABLES.filter((k) => inv[k].length > 0 && inv.tableAt?.[k] === undefined).map((k) => named[k]);
  // A reading with none of them holds how long the device has been up,
  // or nothing at all: the device was read and no table came back.
  if (held.length === 0) {
    if (inv.uptimeSeconds == null) return t(kept.length ? 'reconcile.readKept' : 'reconcile.readNothing');
    held.push(t('reconcile.tables.uptime'));
  }
  const list = listed(held);
  const tables = list.charAt(0).toUpperCase() + list.slice(1);
  return kept.length ? t('reconcile.readAgainKept', { tables, kept: listed(kept) }) : t('reconcile.readAgain', { tables });
}

export interface Change {
  id: string;
  kind: ChangeKind;
  subject: 'device' | 'link';
  title: string;
  details: string[];
  /** Ticked when first shown. */
  accept: boolean;
  addNodes?: TopoNode[];
  addEdges?: TopoEdge[];
  patch?: { id: string; data: Partial<DeviceNodeData> };
  removeNodeIds?: string[];
  removeEdgeIds?: string[];
  /** The drawn device or link the change is about, where it is about one:
   *  what the report above the review shows on the diagram. */
  at?: { nodeId?: string; edgeId?: string };
  /** Listed by the review and no finding for the report above it: a device
   *  whose tables were read again with nothing in them different (`reread`),
   *  where a device says it is, offered as its rack (`location`), or a line
   *  that says who manages a device, offered for removal now that a cable
   *  reaches it (`managedLine`), or another of a device's addresses this
   *  run would have it managed on (`mainAddress`), or the port the run
   *  logged in to it on, where the device keeps another (`port`), or the
   *  role and symbol the run would give it (`role`), or a device that holds
   *  a newer reading than this run's, or a link between two (`older`). Those after the first are
   *  offered again by every crawl until they are taken. */
  aside?: 'reread' | 'location' | 'mainAddress' | 'managedLine' | 'port' | 'role' | 'older';
  /** Told by the report above the review and never offered in it: with no
   *  subnet limit nothing is proposed for removal. It changes nothing if
   *  it is applied. */
  reportOnly?: boolean;
  /** A drawn device this run read in part, and nothing it did read of it is
   *  different: no change of the device. */
  onlyInPart?: boolean;
  /** What none of the run's devices that were read in part was read for,
   *  the same on each of them: said once, above the list. */
  partCommon?: string;
}

export interface ReconcileInput {
  page: { nodes: TopoNode[]; edges: TopoEdge[] };
  topo: BuiltTopology;
  /** The crawl's devices and what they reported. */
  devices: CrawledDevice[];
  /** The run was stopped before it finished: what it does not show, it may
   *  only not have got to. */
  cancelled?: boolean;
  /** The addresses the run failed on, which it says nothing of. */
  failed?: readonly string[];
  /** Whether an address is inside the run's subnet limit. With no limit
   *  nothing is proposed for removal: there is no telling what the run was
   *  meant to cover. */
  inScope: ((address: string) => boolean) | null;
  /** With no limit, still say which crawled devices and discovered links
   *  were not found, as `reportOnly` changes: for the report above the
   *  review. Without it a run with no limit says nothing of them. */
  tellNotFound?: boolean;
}

const FIELDS: [keyof DeviceNodeData, string][] = [
  ['model', 'Model'],
  ['serial', 'Serial'],
  ['osVersion', 'Software'],
  ['hostname', 'Hostname'],
  ['dnsName', 'DNS name'],
  ['role', 'Role'],
  ['stackKind', 'Stack'],
  ['vlan', 'VLAN'],
  ['mac', 'MAC'],
  ['vendor', 'Vendor'],
];

/** What a sighting of a host writes of where it hangs. */
const WHERE_IT_HANGS: ReadonlySet<string> = new Set(['switchPort', 'notes', 'discoveredVia', 'vlan']);

/** What a link a crawl adds is, in the words the review shows: a cable only
 *  where it is one. */
function linkWhat(l: Partial<LinkData>): string {
  if (l.layer3) return t('reconcile.link.layer3');
  if (l.overlay) return t('reconcile.link.tunnel');
  if (l.relation === 'managed') return t('reconcile.link.managed');
  if (l.relation === 'wayOut') return t('reconcile.link.wayOut');
  return t('reconcile.link.cable');
}

/** A link as the review names it: each device, with its port where one is named. */
const linkTitle = (a: string, aPort: string | undefined, b: string, bPort: string | undefined) => `${a}${aPort ? ` ${aPort}` : ''} – ${b}${bPort ? ` ${bPort}` : ''}`;

const mainOf = (data: Partial<DeviceNodeData> | undefined) => data?.addresses?.find((a) => a.isPrimary)?.address ?? data?.addresses?.[0]?.address ?? '';

/** The ports that go with an address a device is moved to, one a line. */
function portLines(had: Partial<DeviceNodeData>, now: LoginPorts): string[] {
  return (['ssh', 'telnet'] as const).flatMap((over) => {
    const field = over === 'ssh' ? 'sshPort' : 'telnetPort';
    if (!(field in now) || now[field] === had[field]) return [];
    const [was, port] = [ownPort(had, over), now[field] ?? USUAL_PORT[over]];
    return [was === undefined ? t(`reconcile.portThere.${over}`, { port }) : t(`reconcile.portThereWas.${over}`, { was, port })];
  });
}

const labelOf = (n: TopoNode | undefined) => String((n?.data as DeviceNodeData | undefined)?.label ?? 'a device');

function addressText(data: Partial<DeviceNodeData>): string {
  return (data.addresses ?? []).map((a) => a.address).filter(Boolean).join(', ');
}

export function reconcile({ page, topo, devices, cancelled, failed, inScope, tellNotFound }: ReconcileInput): Change[] {
  const changes: Change[] = [];
  const byId = new Map(page.nodes.map((n) => [n.id, n]));
  const newById = new Map(topo.nodes.map((n) => [n.id, n]));
  const edgesClaimed = new Set<string>();
  // The devices read in part, told together: what is the same of all is said once.
  const part = partNotes([...topo.nodes.map((n) => (n.data as DeviceNodeData).readInPart), ...topo.updated.map((u) => u.data.readInPart)].flatMap((x) => x ?? []));

  // A reading older than the one a device holds is no word of what has
  // gone or moved since.
  const readInFull = new Set(topo.readInFull.filter((id) => !topo.older.has(id)));
  /** The drawn devices of a name: by its label, or the name it gave itself. */
  const drawnAs = (name: string): string[] => {
    const key = identity(name, '');
    if (!key.startsWith('n:')) return [];
    return page.nodes.filter((n) => n.type === 'device' && [(n.data as DeviceNodeData).label, (n.data as DeviceNodeData).hostname].some((x) => identity(x ?? '', '') === key)).map((n) => n.id);
  };
  const managerOf = (d: DeviceNodeData): string[] => (d.managedBy ? drawnAs(d.managedBy) : []);
  /** The drawn device a host says it hangs off (`SW1 Gi0/3`), if it is one. */
  const placedOn = (where: string): string | undefined => {
    const parts = where.trim().split(/\s+/);
    for (let cut = parts.length; cut > 0; cut -= 1) {
      const hit = drawnAs(parts.slice(0, cut).join(' '))[0];
      if (hit) return hit;
    }
    return undefined;
  };
  /** Whether this run read what says what hangs off a drawn device: the
   *  device itself; the controller that manages it, which lists its
   *  clients; or, for one no run has logged in to, a device it is cabled
   *  to, whose table has what is behind it. */
  const readWhatHangsOff = (id: string): boolean => {
    if (readInFull.has(id)) return true;
    const d = byId.get(id)?.data as DeviceNodeData;
    if (managerOf(d).some((m) => readInFull.has(m))) return true;
    if (readBefore(d)) return false;
    return page.edges.some((e) => (e.source === id || e.target === id) && !(e.data as LinkData | undefined)?.layer3 && readInFull.has(e.source === id ? e.target : e.source));
  };
  /** Hosts seen on another port by a run that did not read the switch they
   *  are drawn on: seen again, and not known to have moved. */
  const notKnownToMove = new Set<string>();

  // Moves first, so their new cables are not also offered as plain additions.
  for (const u of topo.updated) {
    const node = byId.get(u.id);
    const was = (node?.data as DeviceNodeData | undefined)?.switchPort;
    const now = u.data.switchPort;
    if (!node || !was || !now || was === now) continue;
    const oldCables = page.edges.filter(
      (e) => (e.source === u.id || e.target === u.id) && !(e.data as LinkData | undefined)?.layer3 && !(e.data as LinkData | undefined)?.relation,
    );
    const newCables = topo.edges.filter((e) => e.source === u.id || e.target === u.id);
    newCables.forEach((e) => edgesClaimed.add(e.id));
    // The switch it is drawn on has to have been read, and to have it no
    // more: seen elsewhere by another switch alone, it may be behind both.
    const from = placedOn(was);
    if (cancelled || (from !== undefined && !readWhatHangsOff(from))) {
      notKnownToMove.add(u.id);
      continue;
    }
    changes.push({
      id: `move:${u.id}`,
      kind: 'moved',
      subject: 'device',
      title: `${labelOf(node)} moved from ${was} to ${now}`,
      details: ['Re-cables it to the port it is on now and removes the old link.'],
      accept: false,
      patch: u,
      addEdges: newCables,
      removeEdgeIds: oldCables.map((e) => e.id),
      at: { nodeId: u.id },
    });
  }

  // Added devices, each with the links that reach it.
  for (const n of topo.nodes) {
    const d = n.data as DeviceNodeData;
    const withIt = topo.edges.filter(
      (e) => !edgesClaimed.has(e.id) && (e.source === n.id || e.target === n.id) && (!newById.has(e.source) || e.source === n.id || !changes.some((c) => c.addNodes?.some((x) => x.id === e.source))),
    );
    // A link between two new devices goes with whichever is listed first.
    const mine = withIt.filter((e) => !edgesClaimed.has(e.id));
    mine.forEach((e) => edgesClaimed.add(e.id));
    // What is said is every link of the device, whichever row brings it: a
    // device whose links all go with others listed before it is not one
    // that is connected to nothing.
    const itsLinks = topo.edges.filter((e) => e.source === n.id || e.target === n.id).length;
    changes.push({
      id: `add:${n.id}`,
      kind: 'added',
      subject: 'device',
      title: `${d.label}`,
      details: [
        [d.model, addressText(d)].filter(Boolean).join(' · '),
        itsLinks ? t('reconcile.withLinks', { count: itsLinks }) : '',
        d.readInPart ? part.of(d.readInPart) : '',
        d.judgedOn?.reading === 'part' && d.judgedOn.role ? t('reconcile.roleFromPart', { role: d.judgedOn.role }) : '',
      ].filter(Boolean),
      accept: true,
      addNodes: [n],
      addEdges: mine,
      ...(d.readInPart && part.common ? { partCommon: part.common } : {}),
    });
  }

  // Added links between devices already drawn.
  for (const e of topo.edges) {
    if (edgesClaimed.has(e.id)) continue;
    const l = e.data as LinkData;
    const a = byId.get(e.source) ?? newById.get(e.source);
    const b = byId.get(e.target) ?? newById.get(e.target);
    // Seen by a run that both its ends have been read since: how it was.
    const past = topo.older.has(e.source) && topo.older.has(e.target);
    changes.push({
      id: `add-link:${e.id}`,
      kind: 'added',
      subject: 'link',
      title: linkTitle(labelOf(a), l.sourcePortLabel, labelOf(b), l.targetPortLabel),
      details: [linkWhat(l), ...(past ? [t('reconcile.olderLink')] : [])],
      accept: !past,
      addEdges: [e],
      ...(past ? { aside: 'older' as const } : {}),
    });
  }

  // Links already drawn that this run knows more of: a port it names, or
  // that several of them are the member cables of one port-channel. The
  // link stays, under its own id, with everything a person did to it.
  for (const { edge, was, folds, byHand, wayOut } of topo.linkUpdates) {
    const l = edge.data as LinkData;
    const [a, b] = [labelOf(byId.get(edge.source)), labelOf(byId.get(edge.target))];
    const details: string[] = [];
    if (folds.length > 0) {
      const members = folds.map((e) => {
        const d = e.data as LinkData | undefined;
        return `${d?.sourcePortLabel || '?'} – ${d?.targetPortLabel || '?'}`;
      });
      details.push(t('reconcile.link.oneBundle', { count: folds.length, links: members.join(', ') }));
    }
    for (const [name, had, now] of [[a, was.sourcePortLabel, l.sourcePortLabel], [b, was.targetPortLabel, l.targetPortLabel]] as const) {
      if (had !== now) details.push(had ? t('reconcile.link.portWas', { name, was: had, now }) : t('reconcile.link.portNow', { name, now }));
    }
    if (wayOut !== undefined) details.push(t('reconcile.link.defaultRoute', { name: wayOut }));
    changes.push({
      id: `change-link:${edge.id}`,
      kind: 'changed',
      subject: 'link',
      title: linkTitle(a, l.sourcePortLabel, b, l.targetPortLabel),
      details,
      accept: !byHand,
      addEdges: [edge],
      removeEdgeIds: folds.map((e) => e.id),
      at: { edgeId: edge.id },
    });
  }

  // Changed devices: only what actually differs.
  for (const change of topo.updated) {
    if (changes.some((c) => c.id === `move:${change.id}`)) continue;
    const node = byId.get(change.id);
    if (!node) continue;
    const had = node.data as DeviceNodeData;
    // Where it hangs stays as it is drawn where nothing says it moved.
    const u = notKnownToMove.has(change.id) ? { ...change, data: Object.fromEntries(Object.entries(change.data).filter(([k]) => !WHERE_IT_HANGS.has(k))) as Partial<DeviceNodeData> } : change;
    const details: string[] = [];
    for (const [field, label] of FIELDS) {
      const next = u.data[field];
      if (next === undefined || next === had[field]) continue;
      details.push(had[field] ? `${label}: ${String(had[field])} → ${String(next)}` : `${label}: ${String(next)}`);
    }
    if (u.data.managedBy !== undefined && u.data.managedBy !== had.managedBy) {
      details.push(had.managedBy ? `${t('reconcile.field.managedBy')}: ${had.managedBy} → ${u.data.managedBy}` : `${t('reconcile.field.managedBy')}: ${u.data.managedBy}`);
    }
    if (u.data.addresses && addressText(u.data) !== addressText(had)) {
      details.push(`Address: ${addressText(had) || 'none'} → ${addressText(u.data)}`);
      // A run adds addresses and takes one off for one reason only: it
      // read that address on another device and not on this one. Said in
      // words, so nothing leaves a device's list unseen.
      const still = new Set((u.data.addresses ?? []).map((a) => a.address));
      const gone = (had.addresses ?? []).map((a) => a.address).filter((a) => a && !still.has(a));
      if (gone.length > 0) details.push(t('reconcile.addressesTakenOff', { addresses: gone.join(', ') }));
    }
    // The address its checks and logins use, where the run changes it.
    if (u.data.addresses && mainOf(had) && mainOf(u.data) !== mainOf(had)) {
      // It is no longer the device's, or was only ever a neighbour's word.
      const still = u.data.addresses.some((a) => a.address === mainOf(had)) && !readBefore(had);
      details.push(t(still ? 'reconcile.mainAddressDialled' : 'reconcile.mainAddress', { was: mainOf(had), now: mainOf(u.data) }));
    }
    // With the port it answered on there.
    details.push(...portLines(had, u.data));
    // A role judged from a reading in part, and not borne out by the full one.
    if ('role' in u.data && u.data.role === undefined && had.role) details.push(t('reconcile.roleWithdrawn', { role: had.role }));
    if (u.data.role && u.data.judgedOn?.reading === 'part') details.push(t('reconcile.roleFromPart', { role: u.data.role }));
    // The shape that was drawn for it on less, where no role says why.
    if (u.data.deviceType && u.data.deviceType !== had.deviceType && !('role' in u.data)) details.push(t('reconcile.shape'));
    // Its tables read again: a newer reading than the one the device
    // holds. The very reading it holds already (the same result compared
    // again once it was applied) is nothing to offer.
    const tables = u.data.inventory && !sameReading(u.data.inventory, had.inventory) ? u.data.inventory : undefined;
    // A reading that left the earlier tables as they were (it brought none
    // back, or was cut short) says so; the note of a reading cut short
    // this time already does.
    const kept = tables?.readAt !== undefined && tables.readAt > tables.collectedAt;
    // What this reading says differently from the one the device holds: the
    // trunk that lost a VLAN, the root port that moved. Those are findings.
    // An earlier reading than the one it holds says nothing of what changed.
    const past = topo.older.get(change.id);
    const differs = tables && !kept && !past ? inventoryChanges(had.inventory, tables, { earlierInPart: Boolean(had.readInPart), nowInPart: Boolean(u.data.readInPart) }) : [];
    details.push(...differs);
    // Nothing said so far: the review still lists it, since ticked it
    // takes the new tables, and it is no finding.
    const onlyInPart = details.length === 0 && Boolean(u.data.readInPart);
    const reread = details.length === 0 && Boolean(tables) && !('readInPart' in u.data);
    // Which tables were read is said where nothing in them differs, or
    // where some were not read and stay as an earlier run left them.
    if (tables && !kept) {
      if (differs.length === 0 || tables.tableAt) details.push(readAgain(tables));
    }
    else if (tables && !u.data.readInPart) details.push(t('reconcile.readKept'));
    // Cut short this time, with what was not read; or, after such a
    // reading, read in full again.
    if (u.data.readInPart) details.push(part.of(u.data.readInPart));
    else if ('readInPart' in u.data) details.push(t('reconcile.readInFull'));
    if (details.length === 0) continue;
    if (past) details.unshift(t('reconcile.olderReading', { read: runName(past.read), held: runName(past.held) }));
    changes.push({
      id: `change:${u.id}`,
      kind: 'changed',
      subject: 'device',
      title: labelOf(node),
      details,
      accept: !past,
      patch: u,
      at: { nodeId: u.id },
      ...(u.data.readInPart && part.common ? { partCommon: part.common } : {}),
      ...(onlyInPart && !past ? { onlyInPart } : {}),
      ...(past ? { aside: 'older' as const } : reread && details.length === 1 ? { aside: 'reread' as const } : {}),
    });
  }

  // The address this run would have a device managed on, where it is
  // managed on another of its own: offered, and left as it is unless ticked.
  for (const m of topo.mainAddresses) {
    const node = byId.get(m.id);
    if (!node) continue;
    changes.push({
      id: `main-address:${m.id}`,
      kind: 'changed',
      subject: 'device',
      title: t('reconcile.mainAddressTitle', { name: labelOf(node), address: m.now }),
      details: [t('reconcile.mainAddressDetail', { was: m.was, now: m.now }), ...portLines(node.data as DeviceNodeData, m.ports)],
      accept: false,
      patch: { id: m.id, data: { addresses: m.addresses, ...m.ports } },
      at: { nodeId: m.id },
      aside: 'mainAddress',
    });
  }

  // A role or a symbol an earlier version gave it by rules that have been
  // put right since: offered on a line of its own, and ticked only where
  // nobody can have written or chosen it.
  for (const r of topo.rejudged) {
    const node = byId.get(r.id);
    if (!node) continue;
    const had = node.data as DeviceNodeData;
    const drawnAs = (type: DeviceNodeData['deviceType']) => DEVICE_LABEL[type];
    changes.push({
      id: `role:${r.id}`,
      kind: 'changed',
      subject: 'device',
      title: t(r.data.role ? 'reconcile.judgedRoleTitle' : 'reconcile.judgedSymbolTitle', { name: labelOf(node), role: r.role }),
      details: [
        ...(r.data.role ? [`Role: ${had.role} → ${r.data.role}`] : []),
        ...(r.data.deviceType ? [t('reconcile.judgedSymbol', { was: drawnAs(had.deviceType), now: drawnAs(r.data.deviceType) })] : []),
        ...(r.data.roleEvidence ? [t('reconcile.judgedWhy', { why: r.data.roleEvidence })] : []),
        ...(r.byHand ? [t('reconcile.judgedByHand')] : []),
      ],
      accept: !r.byHand,
      patch: { id: r.id, data: r.data },
      at: { nodeId: r.id },
      aside: 'role',
    });
  }

  // Where a device says it is, offered as its rack and left unticked.
  // Racks are told apart without regard to case, as the racks page does, so
  // a rack that already says the same in other capitals is not offered again;
  // and one device reached twice is offered once.
  const sameRackName = (a: string | undefined, b: string) => (a ?? '').trim().toLowerCase() === b.trim().toLowerCase();
  const located = new Set<string>();
  for (const { id, location } of topo.locations) {
    if (located.has(id)) continue;
    const node = byId.get(id) ?? newById.get(id);
    if (!node || node.type !== 'device') continue;
    const was = (node.data as DeviceNodeData).rack?.trim();
    if (sameRackName(was, location)) continue;
    located.add(id);
    changes.push({
      id: `location:${id}`,
      kind: 'changed',
      subject: 'device',
      title: t('reconcile.locationTitle', { name: labelOf(node) }),
      details: [
        t('reconcile.locationDetail', { location }),
        ...(was ? [t('reconcile.locationReplaces', { was, now: location })] : []),
      ],
      accept: false,
      patch: { id, data: { rack: location } },
      ...(byId.has(id) ? { at: { nodeId: id } } : {}),
      aside: 'location',
    });
  }

  // The port the run logged in to a drawn device on. Filled in where the
  // device kept none; where it keeps one, which may have been typed, the
  // new one is offered and left unticked: it is where every later login
  // and every change to the device goes.
  for (const { id, over, port } of topo.ports) {
    const node = byId.get(id);
    if (!node || node.type !== 'device') continue;
    const was = ownPort(node.data as DeviceNodeData, over);
    const field = over === 'ssh' ? 'sshPort' : 'telnetPort';
    changes.push({
      id: `port:${over}:${id}`,
      kind: 'changed',
      subject: 'device',
      title: t('reconcile.portTitle', { name: labelOf(node) }),
      details: [t(was === undefined ? `reconcile.port.${over}` : `reconcile.portReplaces.${over}`, { port, was: was ?? USUAL_PORT[over] })],
      // An earlier run says where it answered then.
      accept: was === undefined && !topo.older.has(id),
      // An undefined in a patch takes the field off.
      patch: { id, data: { [field]: port === USUAL_PORT[over] ? undefined : port } },
      at: { nodeId: id },
      aside: 'port',
    });
  }

  // Removed: drawn by a crawl, inside this run's reach, and reported by
  // none of the devices it was cabled to. A stopped run says nothing of
  // what is gone. With no limit there is no telling what the run was meant
  // to cover, so nothing is proposed; where the report asks, what was not
  // found is told to it all the same, and changes nothing.
  if (!cancelled && (inScope || tellNotFound)) {
    const found = new Set<string>();
    for (const d of devices) {
      found.add(identity(d.hostname, ''));
      for (const a of [d.address, ...d.addresses.map((x) => x.ip)]) if (a) found.add(`a:${a}`);
      for (const nb of namedBy(d)) {
        found.add(identity(nb.shortName || nb.deviceId, ''));
        for (const a of nb.addresses) if (a.ip) found.add(`a:${a.ip}`);
      }
      for (const at of d.attached) {
        if (at.address) found.add(`a:${at.address}`);
      }
    }
    for (const address of failed ?? []) found.add(`a:${address.trim()}`);
    const touched = new Set([...topo.updated.map((u) => u.id)]);
    /** The devices an earlier run drew that this one did not hear of. */
    const unheard: { n: TopoNode; primary: string }[] = [];
    for (const n of page.nodes) {
      if (n.type !== 'device' || touched.has(n.id)) continue;
      const d = n.data as DeviceNodeData;
      if (!d.tags?.includes('discovered')) continue;
      const primary = d.addresses?.find((a) => a.isPrimary)?.address ?? d.addresses?.[0]?.address;
      if (!primary || (inScope && !inScope(primary))) continue;
      const keys = identitiesOfNode(n);
      const hostKey = d.hostname ? identity(d.hostname, '') : null;
      const seen = found.has(`a:${primary}`) || (hostKey && found.has(hostKey)) || keys.some((k) => found.has(k));
      if (!seen) unheard.push({ n, primary });
    }
    // Which of them are gone, and which may only not have been looked at.
    // A device is known by the devices it is cabled to: it may still be
    // there while one of those was not read, and so may what hangs off it.
    // One the page cables to nothing a run has read is known by nobody.
    const crawled = (id: string) => ((byId.get(id)?.data as DeviceNodeData | undefined)?.tags ?? []).includes('discovered');
    const namesNeighbours = new Set(topo.namesNeighbours.filter((id) => readInFull.has(id)));
    const pairKey = (a: string, b: string) => [a, b].sort().join('|');
    const [bySubnet, byCable] = [new Set<string>(), new Set<string>()];
    const cabledTo = new Map<string, Set<string>>();
    for (const e of page.edges) {
      if (e.source === e.target || !isCableLink(e.data as LinkData | undefined) || !crawled(e.source) || !crawled(e.target)) continue;
      cabledTo.set(e.source, (cabledTo.get(e.source) ?? new Set()).add(e.target));
      cabledTo.set(e.target, (cabledTo.get(e.target) ?? new Set()).add(e.source));
      ((e.data as LinkData | undefined)?.fromSubnet ? bySubnet : byCable).add(pairKey(e.source, e.target));
    }
    const onlyBySubnet = new Set([...bySubnet].filter((p) => !byCable.has(p)));
    const missing = new Set(unheard.map((u) => u.n.id));
    const maybeThere = [...missing].filter((id) => [...(cabledTo.get(id) ?? [])].some((x) => !missing.has(x) && !readInFull.has(x)));
    for (const id of maybeThere) missing.delete(id);
    for (let i = 0; i < maybeThere.length; i += 1) {
      for (const x of cabledTo.get(maybeThere[i]!) ?? []) if (missing.delete(x)) maybeThere.push(x);
    }
    /** Whether anything read stands behind saying so: a device that was
     *  read and would have named it, reached over cables between devices
     *  that are all gone. One that names its neighbours would, and so
     *  would the controller of one it manages; a subnet two devices share
     *  joins them only where both are read. */
    const vouchedFor = (id: string): boolean => {
      const seen = new Set([id]);
      const walk = [id];
      for (let i = 0; i < walk.length; i += 1) {
        const at = walk[i]!;
        if (managerOf(byId.get(at)?.data as DeviceNodeData).some((m) => readInFull.has(m))) return true;
        for (const x of cabledTo.get(at) ?? []) {
          if (onlyBySubnet.has(pairKey(at, x))) continue;
          if (namesNeighbours.has(x)) return true;
          if (missing.has(x) && !seen.has(x)) { seen.add(x); walk.push(x); }
        }
      }
      return false;
    };
    for (const { n, primary } of unheard) {
      if (!missing.has(n.id) || !vouchedFor(n.id)) continue;
      const d = n.data as DeviceNodeData;
      const links = page.edges.filter((e) => e.source === n.id || e.target === n.id);
      changes.push(
        inScope
          ? {
              id: `remove:${n.id}`,
              kind: 'removed',
              subject: 'device',
              title: `${d.label} was not found`,
              details: [t('reconcile.notReported', { address: primary }), links.length ? `removes it and its ${links.length} link${links.length === 1 ? '' : 's'}` : 'removes it'],
              accept: false,
              removeNodeIds: [n.id],
              removeEdgeIds: links.map((e) => e.id),
              at: { nodeId: n.id },
            }
          : {
              id: `not-found:${n.id}`,
              kind: 'removed',
              subject: 'device',
              title: `${d.label} was not found`,
              details: [t('reconcile.notFoundNoLimit', { address: primary })],
              accept: false,
              reportOnly: true,
              at: { nodeId: n.id },
            },
      );
    }

    const bundlesRead = new Set(topo.bundlesRead);
    const routesRead = new Set(topo.routesRead);
    const foundPairs = new Set(topo.edges.filter((e) => isCableLink(e.data as LinkData | undefined)).map((e) => pairKey(e.source, e.target)));
    // Discovered links between two devices this run read to their end,
    // not reported. A device read in part may only not have been asked for
    // its neighbours: its silence removes nothing.
    for (const e of page.edges) {
      const l = e.data as LinkData | undefined;
      const discovered = l?.layer3 || (l?.notes ?? '').startsWith('Discovered:');
      if (!discovered || !readInFull.has(e.source) || !readInFull.has(e.target) || topo.seenEdges.has(e.id)) continue;
      // A layer-3 link is what its source routes by the other end, and,
      // where it goes both ways, the other end by it: gone where the routes
      // that would say so were read.
      if (l?.layer3 && !(routesRead.has(e.source) && (l.direction !== 'both' || routesRead.has(e.target)))) continue;
      // Two devices that name no neighbour would not have reported a cable a
      // protocol showed. And a port-channel is not gone while a cable joins
      // the two and neither end's port-channels were read.
      if (!l?.layer3 && !l?.fromSubnet && !namesNeighbours.has(e.source) && !namesNeighbours.has(e.target)) continue;
      if (isBundle(l) && !bundlesRead.has(e.source) && !bundlesRead.has(e.target) && foundPairs.has(pairKey(e.source, e.target))) continue;
      const sig = l?.layer3 ? `l3:${[e.source, e.target].sort().join('::')}` : edgeSignature(e, (id) => id);
      if (topo.seenLinks.has(sig)) continue;
      const title = `${labelOf(byId.get(e.source))} ${l?.sourcePortLabel ?? ''} – ${labelOf(byId.get(e.target))} ${l?.targetPortLabel ?? ''}`.replace(/\s+/g, ' ').trim();
      changes.push(
        inScope
          ? {
              id: `remove-link:${e.id}`,
              kind: 'removed',
              subject: 'link',
              title,
              details: ['Both ends were logged into and neither reported this link'],
              accept: false,
              removeEdgeIds: [e.id],
              at: { edgeId: e.id },
            }
          : {
              id: `not-found-link:${e.id}`,
              kind: 'removed',
              subject: 'link',
              title,
              details: [t('reconcile.linkNotReportedNoLimit')],
              accept: false,
              reportOnly: true,
              at: { edgeId: e.id },
            },
      );
    }
  }

  // A line that says one device manages another, where a cable reaches
  // the managed device now: on the page, or added by this crawl. The cable
  // shows how the device joins the network, and the line would join it a
  // second time. The line is drawn from the controller to the managed
  // device; a cable between the two counts whichever way it is drawn.
  // Offered, unticked, and not by a run that was stopped.
  if (!cancelled) {
    const pairOf = (e: TopoEdge) => [e.source, e.target].sort().join('|');
    const all = [...page.edges, ...topo.edges];
    const hangsOff = (id: string) => {
      const n = newById.get(id) ?? byId.get(id);
      return n?.type === 'device' && ((n.data as DeviceNodeData).tags ?? []).includes('attached');
    };
    const cabled = devicesWithACable(all, hangsOff);
    const cabledPairs = new Set(all.filter((e) => isCableLink(e.data as LinkData | undefined)).map(pairOf));
    for (const e of page.edges) {
      if ((e.data as LinkData | undefined)?.relation !== 'managed') continue;
      if (!cabled.has(e.target) && !cabledPairs.has(pairOf(e))) continue;
      changes.push({
        id: `remove-link:${e.id}`,
        kind: 'removed',
        subject: 'link',
        title: `${labelOf(byId.get(e.source))} – ${labelOf(byId.get(e.target))}`,
        details: [t('reconcile.link.managedSuperseded')],
        accept: false,
        removeEdgeIds: [e.id],
        at: { edgeId: e.id },
        aside: 'managedLine',
      });
    }
  }

  const order: ChangeKind[] = ['added', 'changed', 'moved', 'removed'];
  return changes.sort((a, b) => order.indexOf(a.kind) - order.indexOf(b.kind));
}

/** The page after the accepted changes, and the devices it added. */
export function applyChanges(
  page: { nodes: TopoNode[]; edges: TopoEdge[] },
  accepted: readonly Change[],
): { nodes: TopoNode[]; edges: TopoEdge[]; added: TopoNode[] } {
  const removeNodes = new Set(accepted.flatMap((c) => c.removeNodeIds ?? []));
  const removeEdges = new Set(accepted.flatMap((c) => c.removeEdgeIds ?? []));
  // Several accepted changes may patch one device (what it reported, and
  // where it says it is): each adds to the others rather than replacing them.
  const patches = new Map<string, Partial<DeviceNodeData>>();
  for (const c of accepted) if (c.patch) patches.set(c.patch.id, { ...patches.get(c.patch.id), ...c.patch.data });
  const patched = (n: TopoNode) => (patches.has(n.id) ? ({ ...n, data: { ...n.data, ...patches.get(n.id) } } as TopoNode) : n);
  // A device added by this crawl can be patched in the same step too.
  const added = accepted.flatMap((c) => c.addNodes ?? []).map(patched);
  const nodes = [
    ...page.nodes.filter((n) => !removeNodes.has(n.id)).map(patched),
    ...added,
  ];
  const ids = new Set(nodes.map((n) => n.id));
  const addEdges = accepted.flatMap((c) => c.addEdges ?? []);
  // A drawn link this run knows more of comes back under its own id, and
  // takes its own place in the list.
  const drawn = new Set(page.edges.map((e) => e.id));
  const rewritten = new Map(addEdges.filter((e) => drawn.has(e.id)).map((e) => [e.id, e]));
  const edges = [
    ...page.edges.filter((e) => !removeEdges.has(e.id) && ids.has(e.source) && ids.has(e.target)).map((e) => rewritten.get(e.id) ?? e),
    // A link is only added where both of its ends are on the page afterwards.
    ...addEdges.filter((e) => !drawn.has(e.id) && ids.has(e.source) && ids.has(e.target)),
  ];
  return { nodes, edges, added };
}
