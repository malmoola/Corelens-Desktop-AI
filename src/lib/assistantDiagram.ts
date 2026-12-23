/**
 * What the assistant asks of the diagram, worked out before anything is
 * changed.
 *
 * One call names a page and what to do on it: show devices of the project
 * there, add things the project does not hold, draw links with the port at
 * each end, take devices off, arrange. `planEdit` turns the call and the
 * document as it stands into the next document, or into the reasons it
 * cannot: every name is resolved before anything is changed, so a call is
 * applied whole or not at all, and the caller writes the result as one undo
 * step.
 *
 * A device of the project shown on another page is the same device drawn
 * again: its data whole under an id of its own (`deviceNames.ts` is what
 * makes the two one device to everything that asks by name).
 *
 * Pure: a document in, a document out. Pages the call does not touch keep
 * the objects they had, so the canvas redraws only the page that changed.
 * The sentences here are the tool's answer to the model, in the words the
 * other tools use; what a person reads on the status line is in the
 * catalogue.
 */
import { hangsOffLinks } from './hangsOff';
import { hierarchicalLayout } from './hierarchyLayout';
import { linkStyleDefaults } from './linkDefaults';
import { pageForContent } from './pageRect';
import { withNewPage } from './pages';
import { distinctLinks } from './sameLinks';
import { laidOut, refitZones } from './zones';
import {
  deviceOfNode,
  drawingOn,
  knownDevices,
  looksLikeIp,
  macDigits,
  preferredDrawing,
  resolveDevice,
  type KnownDevice,
} from './deviceNames';
import type { ProjectDocument, ProjectPage, TopoEdge, TopoNode } from '../state/store';
import { SHAPE_DEVICE_TYPES, type DeviceNodeData, type DeviceType, type LinkData } from '../types/domain';

/** One thing to add that the project does not hold. */
export interface AddedThing {
  name: string;
  kind?: string | null;
  address?: string | null;
  mac?: string | null;
  vendor?: string | null;
  model?: string | null;
  note?: string | null;
}

/** One link to draw. */
export interface LinkAsked {
  a: string;
  aPort?: string | null;
  b: string;
  bPort?: string | null;
  label?: string | null;
}

/** What one `edit_diagram` call asks, as the backend hands it on. */
export interface EditArgs {
  diagramPage?: string | null;
  newPage?: string | null;
  renameTo?: string | null;
  place?: string[];
  add?: AddedThing[];
  connect?: LinkAsked[];
  remove?: string[];
  keepOnly?: string[];
  evenIfLast?: boolean;
  arrange?: string | null;
}

export interface EditCounts {
  placed: number;
  added: number;
  links: number;
  removed: number;
}

export type EditPlan =
  | {
      ok: true;
      doc: ProjectDocument;
      pageId: string;
      pageName: string;
      newPage: boolean;
      counts: EditCounts;
      /** False when the page already was as asked: nothing to write. */
      changed: boolean;
      /** What was done, for the model. */
      summary: string;
    }
  | { ok: false; problems: string[] };

const dataOf = (n: TopoNode) => n.data as DeviceNodeData;
const labelOf = (n: TopoNode) => String(dataOf(n).label ?? '').trim();
const quoted = (names: string[]) => names.map((n) => `"${n}"`).join(', ');
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
/** Names in an answer: the first twenty, and how many more. */
const listed = (names: string[]) => (names.length > 20 ? `${quoted(names.slice(0, 20))} and ${names.length - 20} more` : quoted(names));

/** A thing on the page that is a device, not a shape drawn about the diagram. */
function isThing(n: TopoNode): boolean {
  return n.type === 'device' && !SHAPE_DEVICE_TYPES.has(String(dataOf(n).deviceType));
}

/** Up to three device names like the one asked for, to put a wrong name right. */
function closest(devices: readonly KnownDevice[], wanted: string): string[] {
  const w = wanted.trim().toLowerCase();
  const stem = w.slice(0, 3);
  const out: string[] = [];
  for (const d of devices) {
    const label = labelOf(preferredDrawing(d).node);
    const l = label.toLowerCase();
    if (!label || out.includes(label)) continue;
    if (l.includes(w) || w.includes(l) || (stem.length === 3 && l.startsWith(stem))) out.push(label);
    if (out.length === 3) break;
  }
  return out;
}

const SIZE = { width: 76, height: 76 };
const sizeOf = (n: TopoNode) => ({ width: n.width ?? SIZE.width, height: n.height ?? SIZE.height });

/** Where new things go on a page that keeps its arrangement: under the
 *  thing each is linked to, in a row, clear of what is already there; the
 *  rest in a block under everything. */
export function placeFresh(nodes: TopoNode[], edges: TopoEdge[], fresh: ReadonlySet<string>): Map<string, { x: number; y: number }> {
  const at = new Map<string, { x: number; y: number }>();
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const taken: { x: number; y: number; w: number; h: number }[] = nodes
    .filter((n) => !fresh.has(n.id))
    .map((n) => ({ x: n.position.x, y: n.position.y, w: sizeOf(n).width, h: sizeOf(n).height }));
  const free = (x: number, y: number, w: number, h: number) =>
    !taken.some((t) => x < t.x + t.w + 24 && t.x < x + w + 24 && y < t.y + t.h + 24 && t.y < y + h + 24);
  const anchorOf = (id: string): TopoNode | undefined => {
    for (const e of edges) {
      const other = e.source === id ? e.target : e.target === id ? e.source : null;
      if (other && !fresh.has(other)) return byId.get(other);
    }
    return undefined;
  };
  const loose: TopoNode[] = [];
  const under = new Map<string, TopoNode[]>();
  for (const n of nodes) {
    if (!fresh.has(n.id)) continue;
    const anchor = anchorOf(n.id);
    if (!anchor) loose.push(n);
    else under.set(anchor.id, [...(under.get(anchor.id) ?? []), n]);
  }
  const STEP_X = 120;
  const STEP_Y = 140;
  for (const [anchorId, group] of under) {
    const anchor = byId.get(anchorId)!;
    const centre = anchor.position.x + sizeOf(anchor).width / 2;
    const perRow = 8;
    group.forEach((n, i) => {
      const row = Math.floor(i / perRow);
      const inRow = Math.min(perRow, group.length - row * perRow);
      const { width, height } = sizeOf(n);
      const x = Math.round(centre - (inRow * STEP_X) / 2 + (i % perRow) * STEP_X + (STEP_X - width) / 2);
      let y = anchor.position.y + sizeOf(anchor).height + 80 + row * STEP_Y;
      for (let tries = 0; tries < 60 && !free(x, y, width, height); tries += 1) y += STEP_Y;
      at.set(n.id, { x, y });
      taken.push({ x, y, w: width, h: height });
    });
  }
  if (loose.length) {
    const bottom = taken.reduce((m, t) => Math.max(m, t.y + t.h), 0);
    const { moved } = hierarchicalLayout(
      loose.map((n) => ({ id: n.id, deviceType: dataOf(n).deviceType, ...sizeOf(n) })),
      [
        ...edges.filter((e) => fresh.has(e.source) && fresh.has(e.target)).map((e) => ({ source: e.source, target: e.target })),
        ...hangsOffLinks(loose),
      ],
      { originX: 80, originY: bottom + 80 },
    );
    for (const [id, p] of moved) at.set(id, p);
  }
  return at;
}

/** The whole page laid out top to bottom by what connects to what, as
 *  Arrange by layer does: locked and hand-placed devices stay. */
export function arrangeLayers(nodes: TopoNode[], edges: TopoEdge[], fresh: ReadonlySet<string>): { nodes: TopoNode[]; tiers: number } {
  const devices = laidOut(nodes);
  const { moved, tiers } = hierarchicalLayout(
    devices.map((n) => ({
      id: n.id,
      deviceType: dataOf(n).deviceType,
      ...sizeOf(n),
      // A lock is on one drawing. What was just drawn has not been placed, so
      // nothing holds it where it is, whatever its original says.
      locked: !fresh.has(n.id) && Boolean(dataOf(n).locked),
      // Something just drawn has no place yet, whoever placed its original.
      pinned: !fresh.has(n.id) && dataOf(n).placedBy === 'hand',
      x: n.position.x,
      y: n.position.y,
    })),
    [
      ...distinctLinks(edges).map((e) => ({ source: e.source, target: e.target, direction: (e.data as LinkData | undefined)?.direction })),
      ...hangsOffLinks(devices),
    ],
    { originX: 80, originY: 80 },
  );
  if (moved.size === 0) return { nodes, tiers };
  const frames = refitZones(nodes, moved);
  return {
    tiers,
    nodes: nodes.map((n) => {
      const to = moved.get(n.id);
      if (to) return { ...n, position: to, data: { ...n.data, placedBy: 'layout' } } as TopoNode;
      const frame = frames.get(n.id);
      return frame ? ({ ...n, position: { x: frame.x, y: frame.y }, width: frame.width, height: frame.height } as TopoNode) : n;
    }),
  };
}

const samePort = (a: string | null | undefined, b: string | null | undefined) => (a ?? '').trim().toLowerCase() === (b ?? '').trim().toLowerCase();

/**
 * The document after one `edit_diagram` call, or why the call cannot be
 * carried out. `known` is what the backend resolved the call's names to on
 * the saved project (name to node id), so a name every other tool accepts
 * means the same device here; `uid` makes the ids of what is drawn.
 */
export function planEdit(doc: ProjectDocument, args: EditArgs, known: Readonly<Record<string, string>>, uid: () => string): EditPlan {
  const problems: string[] = [];
  const place = args.place ?? [];
  const add = args.add ?? [];
  const connect = args.connect ?? [];
  const remove = args.remove ?? [];
  const keepOnly = args.keepOnly ?? [];

  // ---- the page -----------------------------------------------------
  const asNew = Boolean(args.newPage?.trim());
  let base = doc;
  let page: ProjectPage | undefined;
  if (asNew) {
    base = withNewPage(doc, args.newPage!.trim(), uid());
    page = base.pages[base.pages.length - 1]!;
  } else if (args.diagramPage?.trim()) {
    const wanted = args.diagramPage.trim().toLowerCase();
    page = doc.pages.find((p) => p.name.trim().toLowerCase() === wanted);
    if (!page) return { ok: false, problems: [`The diagram has no page called "${args.diagramPage.trim()}". Its pages: ${quoted(doc.pages.map((p) => p.name))}.`] };
  } else {
    page = doc.pages.find((p) => p.id === doc.activePageId) ?? doc.pages[0];
  }
  if (!page) return { ok: false, problems: ['The project has no page to draw on.'] };
  const pageId = page.id;
  let pageName = page.name;

  // ---- who is who ---------------------------------------------------
  const devices = knownDevices(doc);
  /** The device a name means, by the backend's answer first. */
  const find = (name: string): { device?: KnownDevice; why?: 'none' | 'many'; many?: KnownDevice[] } => {
    const id = known[name];
    const byId = id ? deviceOfNode(devices, id) : undefined;
    if (byId) return { device: byId };
    const r = resolveDevice(devices, name);
    if (r.kind === 'one') return { device: r.device };
    return r.kind === 'none' ? { why: 'none' } : { why: 'many', many: r.devices };
  };
  const unknown: string[] = [];
  const ambiguous: string[] = [];
  const miss = (name: string, r: ReturnType<typeof find>) => {
    if (r.why === 'many') {
      const which = (r.many ?? []).map((d) => {
        const n = preferredDrawing(d).node;
        return `${labelOf(n)} at ${dataOf(n).addresses?.[0]?.address || 'no address'}`;
      });
      const said = `"${name}" (${which.join('; ')})`;
      if (!ambiguous.includes(said)) ambiguous.push(said);
    } else {
      const like = closest(devices, name);
      const said = like.length ? `"${name}" (closest: ${like.join(', ')})` : `"${name}"`;
      if (!unknown.includes(said)) unknown.push(said);
    }
  };

  let nodes = [...page.nodes];
  let edges = [...page.edges];
  let probes = doc.probes;
  const fresh = new Set<string>();
  /** What a name in this call means on this page: a node id. */
  const onPage = new Map<string, string>();
  const key = (name: string) => name.trim().toLowerCase();

  // ---- place --------------------------------------------------------
  let placed = 0;
  const alreadyThere: string[] = [];
  const placedDevices = new Map<KnownDevice, string>();
  for (const name of place) {
    const r = find(name);
    if (!r.device) {
      miss(name, r);
      continue;
    }
    const here = drawingOn(r.device, pageId);
    const again = placedDevices.get(r.device);
    if (here || again) {
      onPage.set(key(name), here?.node.id ?? again!);
      if (here) alreadyThere.push(labelOf(here.node));
      continue;
    }
    const source = preferredDrawing(r.device).node;
    const data = { ...(source.data as Record<string, unknown>) };
    // Another drawing, so not in the original's group or rack unit, not
    // yet placed by anyone, and not locked where it has never been put.
    delete data.groupId;
    delete data.rackU;
    delete data.placedBy;
    delete data.locked;
    const id = uid();
    nodes.push({ id, type: 'device', position: { x: 0, y: 0 }, ...sizeOf(source), data } as TopoNode);
    fresh.add(id);
    placedDevices.set(r.device, id);
    onPage.set(key(name), id);
    placed += 1;
  }

  // ---- add ----------------------------------------------------------
  let added = 0;
  const held: string[] = [];
  const allNodes = devices.flatMap((d) => d.drawings.map((x) => x.node));
  for (const thing of add) {
    const name = thing.name.trim();
    const r = find(name);
    if (r.device || r.why === 'many') {
      held.push(`"${name}" is already a device of this project`);
      continue;
    }
    const address = thing.address?.trim() ?? '';
    if (address && !looksLikeIp(address)) {
      problems.push(`"${address}" is not an IP address.`);
      continue;
    }
    const sameAddress = address ? allNodes.find((n) => (dataOf(n).addresses ?? []).some((a) => a.address?.trim().toLowerCase() === address.toLowerCase())) : undefined;
    if (sameAddress) {
      held.push(`"${name}": the project already has ${address} as "${labelOf(sameAddress)}"`);
      continue;
    }
    const mac = macDigits(thing.mac);
    const sameMac = mac ? allNodes.find((n) => macDigits(dataOf(n).mac) === mac) : undefined;
    if (sameMac) {
      held.push(`"${name}": the project already has that MAC as "${labelOf(sameMac)}"`);
      continue;
    }
    const id = uid();
    const data: Partial<DeviceNodeData> = {
      label: name,
      deviceType: (thing.kind?.trim() || 'generic') as DeviceType,
      tags: [],
      addresses: address ? [{ id: uid(), label: '', address, isPrimary: true }] : [],
      locked: false,
      maintenance: false,
      showDetails: true,
      discoveredVia: 'Assistant',
      ...(thing.mac?.trim() ? { mac: thing.mac.trim() } : {}),
      ...(thing.vendor?.trim() ? { vendor: thing.vendor.trim() } : {}),
      ...(thing.model?.trim() ? { model: thing.model.trim() } : {}),
      ...(thing.note?.trim() ? { notes: thing.note.trim() } : {}),
    };
    nodes.push({ id, type: 'device', position: { x: 0, y: 0 }, ...SIZE, data } as TopoNode);
    fresh.add(id);
    onPage.set(key(name), id);
    // A link may name it by its address as well.
    if (address && !onPage.has(key(address))) onPage.set(key(address), id);
    added += 1;
  }

  /** The node a name means on this page, as it stands now. */
  const nodeHere = (name: string): { id?: string; why?: string } => {
    const mine = onPage.get(key(name));
    if (mine && nodes.some((n) => n.id === mine)) return { id: mine };
    const r = find(name);
    if (!r.device) {
      miss(name, r);
      return { why: 'unknown' };
    }
    const drawn = r.device.drawings.find((d) => d.pageId === pageId && nodes.some((n) => n.id === d.node.id));
    const id = drawn?.node.id ?? placedDevices.get(r.device);
    return id ? { id } : { why: 'elsewhere' };
  };

  // ---- remove, keep only ---------------------------------------------
  const going = new Set<string>();
  const notHere: string[] = [];
  if (remove.length) {
    for (const name of remove) {
      const r = nodeHere(name);
      if (r.id) going.add(r.id);
      else if (r.why === 'elsewhere') notHere.push(name);
    }
  } else if (keepOnly.length) {
    const keep = new Set<string>();
    for (const name of keepOnly) {
      const r = nodeHere(name);
      if (r.id) keep.add(r.id);
      else if (r.why === 'elsewhere') notHere.push(name);
    }
    for (const n of nodes) if (isThing(n) && !keep.has(n.id)) going.add(n.id);
  }
  if (notHere.length) problems.push(`Not on page "${pageName}": ${quoted(notHere)}. get_diagram with diagram_page lists what is.`);
  let removed = 0;
  /** Devices that went from the project, not only from this page. */
  const leftProject: string[] = [];
  /** Locked devices asked to go, which stay. */
  const lockedKept: string[] = [];
  let checksGone = 0;
  if (going.size && problems.length === 0 && unknown.length === 0 && ambiguous.length === 0) {
    // A locked device stays where it is, as it does when the engineer
    // deletes a selection that holds one.
    for (const id of [...going]) {
      const node = nodes.find((n) => n.id === id)!;
      if (dataOf(node).locked) {
        going.delete(id);
        lockedKept.push(labelOf(node) || id);
      }
    }
    // A device this page is the only drawing of goes from the project when
    // it goes from the page. What holds a login, a check, the engineer's
    // own notes or what discovery read is not deleted that way unless that
    // was asked for.
    const probed = new Set(probes.map((p) => p.objectId));
    const last: string[] = [];
    const leaving: string[] = [];
    const moveChecks = new Map<string, string>();
    for (const id of going) {
      const node = nodes.find((n) => n.id === id)!;
      const device = deviceOfNode(devices, id);
      const other = device?.drawings.find((d) => d.node.id !== id && !(d.pageId === pageId && going.has(d.node.id)));
      if (other) {
        // Its checks stay with the device, on a drawing that remains.
        if (probed.has(id)) moveChecks.set(id, other.node.id);
        continue;
      }
      const d = dataOf(node);
      const name = labelOf(node) || id;
      leaving.push(name);
      const linkChecked = edges.some((e) => (e.source === id || e.target === id) && probed.has(e.id));
      const holds =
        d.sshCredentialId || d.snmpCredentialId || d.inventory || probed.has(id) || linkChecked ||
        d.notes?.trim() || d.comments?.length || d.attachments?.length;
      if (!args.evenIfLast && holds) last.push(name);
    }
    if (last.length) {
      const also = leaving.filter((n) => !last.includes(n));
      problems.push(
        `${quoted(last)} ${last.length === 1 ? 'is' : 'are'} drawn only on page "${pageName}" and ${last.length === 1 ? 'holds' : 'hold'} a saved login, a check or what discovery read, or the engineer's notes, comments or attachments, so taking ${last.length === 1 ? 'it' : 'them'} off would delete ${last.length === 1 ? 'it' : 'them'} from the project. Make a page that shows only what is wanted (new_page with place), or pass even_if_last when the engineer asked to delete ${last.length === 1 ? 'it' : 'them'}.` +
          (also.length ? ` This call would also delete ${listed(also)} from the project, drawn only on this page too.` : ''),
      );
    } else if (going.size) {
      const goneEdges = new Set(edges.filter((e) => going.has(e.source) || going.has(e.target)).map((e) => e.id));
      nodes = nodes.filter((n) => !going.has(n.id));
      edges = edges.filter((e) => !goneEdges.has(e.id));
      const touched = probes.some((p) => going.has(p.objectId) || goneEdges.has(p.objectId));
      if (touched) {
        const before = probes.length;
        probes = probes
          .filter((p) => !goneEdges.has(p.objectId) && !(going.has(p.objectId) && !moveChecks.has(p.objectId)))
          .map((p) => (moveChecks.has(p.objectId) ? { ...p, objectId: moveChecks.get(p.objectId)! } : p));
        checksGone = before - probes.length;
      }
      removed = going.size;
      leftProject.push(...leaving);
    }
  }

  // ---- connect ------------------------------------------------------
  let drawn = 0;
  let alreadyDrawn = 0;
  let portsAdded = 0;
  const style = linkStyleDefaults(page.canvas.linkStyle);
  for (const link of connect) {
    const a = nodeHere(link.a);
    const b = nodeHere(link.b);
    const offPage = [a.why === 'elsewhere' ? link.a : null, b.why === 'elsewhere' ? link.b : null].filter((x): x is string => !!x);
    if (offPage.length) problems.push(`Link ${link.a} - ${link.b}: ${quoted(offPage)} ${offPage.length === 1 ? 'is' : 'are'} not on page "${pageName}". Put ${offPage.length === 1 ? 'it' : 'them'} in place first.`);
    if (!a.id || !b.id) continue;
    if (a.id === b.id) {
      problems.push(`Link ${link.a} - ${link.b}: both names mean the same device.`);
      continue;
    }
    const aPort = link.aPort?.trim() ?? '';
    const bPort = link.bPort?.trim() ?? '';
    const between = edges.filter((e) => (e.source === a.id && e.target === b.id) || (e.source === b.id && e.target === a.id));
    const portsOf = (e: TopoEdge) => {
      const d = (e.data ?? {}) as Partial<LinkData>;
      return e.source === a.id ? [d.sourcePortLabel, d.targetPortLabel] : [d.targetPortLabel, d.sourcePortLabel];
    };
    if (between.some((e) => samePort(portsOf(e)[0], aPort) && samePort(portsOf(e)[1], bPort))) {
      alreadyDrawn += 1;
    } else {
      const bare = aPort || bPort ? between.find((e) => !portsOf(e)[0]?.trim() && !portsOf(e)[1]?.trim()) : undefined;
      if (bare) {
        // A link drawn without ports gains them, each at its own end.
        const forward = bare.source === a.id;
        edges = edges.map((e) =>
          e.id === bare.id
            ? ({ ...e, data: { ...(e.data as LinkData), sourcePortLabel: forward ? aPort : bPort, targetPortLabel: forward ? bPort : aPort, ...(link.label?.trim() && !(e.data as LinkData).label ? { label: link.label.trim() } : {}) } } as TopoEdge)
            : e,
        );
        portsAdded += 1;
      } else {
        edges.push({
          id: uid(),
          source: a.id,
          target: b.id,
          type: 'live',
          data: {
            ...style,
            sourcePortLabel: aPort,
            targetPortLabel: bPort,
            label: link.label?.trim() ?? '',
            enabled: true,
            maintenance: false,
            healthRule: { type: 'both-endpoints' },
          } as LinkData,
        } as TopoEdge);
        drawn += 1;
      }
    }
    // A thing added here hangs off the port it was found on: what a crawl
    // writes, and what the layout reads to put a switch above its hosts.
    for (const [hostId, otherId, port] of [
      [a.id, b.id, bPort],
      [b.id, a.id, aPort],
    ] as const) {
      const host = nodes.find((n) => n.id === hostId)!;
      const other = nodes.find((n) => n.id === otherId)!;
      if (!fresh.has(hostId) || dataOf(host).discoveredVia !== 'Assistant' || dataOf(host).switchPort) continue;
      if (dataOf(other).discoveredVia === 'Assistant' && fresh.has(otherId)) continue;
      nodes = nodes.map((n) => (n.id === hostId ? ({ ...n, data: { ...n.data, switchPort: `${labelOf(other)} ${port}`.trim() } } as TopoNode) : n));
    }
  }

  if (unknown.length) problems.unshift(`Not devices of this project: ${unknown.join(', ')}. list_devices shows them; add is for a thing the project does not hold.`);
  if (ambiguous.length) problems.unshift(`More than one device answers to: ${ambiguous.join(', ')}. Name it by its address.`);
  if (held.length) problems.push(`${held.join('; ')}. Use place for a device the project has.`);

  // ---- rename -------------------------------------------------------
  const renameTo = args.renameTo?.trim();
  if (renameTo && renameTo.toLowerCase() !== pageName.trim().toLowerCase()) {
    if (base.pages.some((p) => p.id !== pageId && p.name.trim().toLowerCase() === renameTo.toLowerCase())) problems.push(`Another page is already called "${renameTo}".`);
  }

  if (problems.length) return { ok: false, problems };

  // ---- arrange ------------------------------------------------------
  const how = args.arrange === 'layers' || args.arrange === 'keep' ? args.arrange : asNew ? 'layers' : 'keep';
  let arranged = '';
  let moved = false;
  let sheet = page.canvas.sheetRect;
  if (how === 'layers' && (args.arrange === 'layers' || fresh.size > 0)) {
    const out = arrangeLayers(nodes, edges, fresh);
    moved = out.nodes !== nodes;
    nodes = out.nodes;
    sheet = pageForContent(nodes);
    arranged = ` Arranged in ${plural(out.tiers, 'layer', 'layers')}.`;
  } else if (fresh.size > 0) {
    const at = placeFresh(nodes, edges, fresh);
    nodes = nodes.map((n) => {
      const to = at.get(n.id);
      return to ? ({ ...n, position: to, data: { ...n.data, placedBy: 'layout' } } as TopoNode) : n;
    });
    arranged = ' New things were placed beside what they connect to; nothing else moved.';
  }

  const renamed = Boolean(renameTo) && renameTo !== page.name;
  if (renameTo) pageName = renameTo;
  const changed = asNew || renamed || moved || placed + added + drawn + portsAdded + removed > 0;
  const nextPage: ProjectPage = { ...page, name: pageName, nodes, edges, canvas: sheet === page.canvas.sheetRect ? page.canvas : { ...page.canvas, sheetRect: sheet } };
  const next: ProjectDocument = {
    ...base,
    pages: base.pages.map((p) => (p.id === pageId ? nextPage : p)),
    activePageId: pageId,
    probes,
  };

  const did = [
    `placed ${plural(placed, 'device', 'devices')} of the project`,
    `added ${added}`,
    `drew ${plural(drawn, 'link', 'links')}`,
    `removed ${removed}`,
  ].join(', ');
  const notes: string[] = [];
  if (alreadyThere.length) notes.push(` Already on the page: ${alreadyThere.join(', ')}.`);
  if (alreadyDrawn) notes.push(` ${plural(alreadyDrawn, 'link was', 'links were')} already drawn.`);
  if (portsAdded) notes.push(` ${plural(portsAdded, 'link', 'links')} drawn without ports got them.`);
  if (renamed) notes.push(` The page was "${page.name}".`);
  if (leftProject.length) notes.push(` ${plural(leftProject.length, 'device', 'devices')} left the project, not only the page: ${listed(leftProject)}.`);
  if (checksGone) notes.push(` ${plural(checksGone, 'check', 'checks')} on what went ${checksGone === 1 ? 'was' : 'were'} removed with it.`);
  if (lockedKept.length) notes.push(` Locked, so left in place: ${listed(lockedKept)}. The engineer unlocks a device to remove it.`);
  const summary = changed
    ? `Page "${pageName}" (${asNew ? 'new, ' : ''}now in front): ${did}.${notes.join('')}${arranged} Undo in Corelens takes all of it back as one step. No checks were added.`
    : `Page "${pageName}" already is as asked; nothing was changed.${notes.join('')}`;
  return { ok: true, doc: changed ? next : doc, pageId, pageName, newPage: asNew, counts: { placed, added, links: drawn, removed }, changed, summary };
}
