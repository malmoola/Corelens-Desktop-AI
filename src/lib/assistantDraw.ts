/**
 * A discovery run drawn on a page at the assistant's asking, worked out
 * before anything is changed.
 *
 * The run is drawn by what the review of a crawl uses, in the same order:
 * the topology built against what the page already holds, the changes
 * reconciled, and only additions and updates the review would offer ticked
 * applied. No device is removed and nothing is moved: a device a run did not
 * see is not evidence it left the network. A drawn cable that is a member of
 * a port-channel goes into it, as the review ticks, and the answer says so. The whole run, only the devices
 * named, or a device and what it saw (`narrowSource.ts`).
 *
 * Where a device is logged in to is the engineer's to say. A drawn device
 * the run met at its address on another port than it is dialled on, and
 * under another name, may be another box: it is left as it is, and that is
 * said. Its port is taken only where the run names that very device.
 *
 * A device the project already holds on another page is drawn here as that
 * device, with what the project knows of it (its name, its login), not as a
 * stranger of the same name.
 *
 * Pure: a document and a run in, a document out. No check is added.
 */
import { arrangeLayers, placeFresh } from './assistantDiagram';
import { crawlChangesOn } from './crawlApply';
import { USUAL_PORT } from './devicePort';
import { deviceOfNode, knownDevices, preferredDrawing, resolveDevice, type KnownDevice } from './deviceNames';
import { narrowRows, runRows } from './narrowSource';
import { pageForContent } from './pageRect';
import { withNewPage } from './pages';
import { reconcile } from './reconcile';
import { keptIdentities, listedIdentities, reviewable } from './reviewFilter';
import { boxBehindAnotherPort, buildTopology, identitiesOfNode, namesDrawn, type TopologySource } from './topology';
import type { ProjectDocument, ProjectPage, TopoNode } from '../state/store';
import type { DeviceNodeData } from '../types/domain';

/** What one `draw_discovery` call asks, as the backend hands it on. */
export interface DrawArgs {
  run: string;
  runKind: 'collection' | 'crawl';
  only?: string[] | null;
  around?: string[] | null;
  hops?: number | null;
  diagramPage?: string | null;
  newPage?: string | null;
}

export type DrawPlan =
  | {
      ok: true;
      doc: ProjectDocument;
      pageId: string;
      pageName: string;
      newPage: boolean;
      counts: { devices: number; links: number; updated: number; corrected: number; folded: number };
      /** False when the page already showed all of it. */
      changed: boolean;
      summary: string;
    }
  | { ok: false; problems: string[] };

const dataOf = (n: TopoNode) => n.data as DeviceNodeData;
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
const quoted = (names: string[]) => names.map((n) => `"${n}"`).join(', ');

/** Every name the project knows a device by, for finding it in a run. */
function aliasesOf(device: KnownDevice): string[] {
  const out: string[] = [];
  for (const { node } of device.drawings) {
    const d = dataOf(node);
    for (const x of [d.label, d.hostname, d.dnsName, ...(d.addresses ?? []).map((a) => a.address)]) {
      const v = (x ?? '').trim();
      if (v && !out.includes(v)) out.push(v);
    }
  }
  return out;
}

export function planDraw(
  doc: ProjectDocument,
  /** `readAt`: when the run read its devices, where that is known. */
  source: TopologySource & { readAt?: number },
  args: DrawArgs,
  known: Readonly<Record<string, string>>,
  projectId: string,
  uid: () => string,
): DrawPlan {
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
  if (source.devices.length === 0 && source.notVisited.length === 0) {
    return { ok: false, problems: [`Run ${args.run} holds no device to draw.`] };
  }

  // ---- which of the run ---------------------------------------------
  const devices = knownDevices(doc);
  const names = (list: string[]) =>
    list.map((name) => {
      const id = known[name];
      const device = (id ? deviceOfNode(devices, id) : undefined) ?? (() => {
        const r = resolveDevice(devices, name);
        return r.kind === 'one' ? r.device : undefined;
      })();
      return [name, ...(device ? aliasesOf(device) : [])];
    });
  const only = args.only?.length ? names(args.only) : undefined;
  const around = !only && args.around?.length ? names(args.around) : undefined;
  let keep: Set<string> = new Set();
  let narrowedTo = '';
  if (only || around) {
    const narrowed = narrowRows(source, { only, around, hops: args.hops ?? 1 });
    if (narrowed.missing.length) {
      return { ok: false, problems: [`Run ${args.run} does not hold ${quoted(narrowed.missing)}. Name devices as the run saw them (ask_network devices lists them), or start a discovery that reaches them.`] };
    }
    keep = keptIdentities(narrowed.picked, runRows(source));
    const hops = Math.max(0, Math.min(3, args.hops ?? 1));
    narrowedTo = only
      ? ` Only ${plural(narrowed.picked.length, 'device', 'devices')} of the run, as asked.`
      : ` ${quoted((args.around ?? []).slice(0, 5))} and what was seen within ${plural(hops, 'hop', 'hops')}: ${plural(narrowed.picked.length, 'device', 'devices')} of the run.`;
  }

  // ---- what the run changes on the page ------------------------------
  const bottom = page.nodes.reduce((m, n) => Math.max(m, n.position.y + 120), 0);
  const layer = (name: string) => (page.canvas.layers ?? []).find((l) => l.name.toLowerCase() === name)?.id;
  const topo = buildTopology(source, projectId, {
    origin: { x: 80, y: bottom + 80 },
    nodeStyle: page.canvas.nodeStyle,
    linkPath: page.canvas.linkStyle?.pathType,
    existingNodes: page.nodes,
    existingEdges: page.edges,
    checks: doc.probes,
    views: { physical: layer('physical'), logical: layer('logical') },
    ...(source.readAt !== undefined ? { collectedAt: source.readAt } : {}),
  });
  // A device the project already holds elsewhere arrives as that device.
  const elsewhere = devices.filter((d) => !d.drawings.some((x) => x.pageId === pageId));
  const byIdentity = new Map<string, KnownDevice | null>();
  for (const d of elsewhere) {
    for (const key of new Set(d.drawings.flatMap((x) => identitiesOfNode(x.node)))) {
      // An identity two devices share says nothing about which one this is.
      byIdentity.set(key, byIdentity.has(key) && byIdentity.get(key) !== d ? null : d);
    }
  }
  const asProjectDevice = (n: TopoNode): TopoNode => {
    if (n.type !== 'device') return n;
    const hit = identitiesOfNode(n)
      .map((k) => byIdentity.get(k))
      .find((d) => d !== undefined);
    if (!hit) return n;
    const theirs = n.data as DeviceNodeData;
    const met = { name: theirs.hostname || theirs.label, serial: theirs.serial, sshPort: theirs.sshPort ?? USUAL_PORT.ssh };
    const drawings = hit.drawings.map((x) => dataOf(x.node));
    // Two boxes behind one address, and this one is not the project's.
    if (theirs.discoveredVia === 'Logged in' && drawings.every((d) => boxBehindAnotherPort(d, met))) return n;
    const mine = { ...(preferredDrawing(hit).node.data as Record<string, unknown>) };
    delete mine.groupId;
    delete mine.rackU;
    delete mine.placedBy;
    // The lock is the other drawing's: this one has not been placed yet.
    delete mine.locked;
    // What the project says of it stands; the run fills in what it lacks.
    const data = { ...n.data };
    // The address alone says it is that device: the port is not its own.
    if (!drawings.some((d) => namesDrawn(d, met))) {
      delete data.sshPort;
      delete data.telnetPort;
    }
    return { ...n, data: { ...data, ...mine } } as TopoNode;
  };
  const unsure = new Map(topo.ports.filter((p) => !p.same).map((p) => [p.id, p.port]));
  const offered = reviewable(reconcile({ page, topo, devices: source.devices, inScope: null }), page, topo, keep, listedIdentities(runRows(source)));
  // What a later run has read again stays as that run read it.
  const newer = offered.filter((c) => c.aside === 'older' && c.subject === 'device').length;
  const changes = offered
    .filter((c) => (c.kind === 'added' || c.kind === 'changed') && c.accept && !(c.patch && unsure.has(c.patch.id)))
    .map((c) => (c.addNodes ? { ...c, addNodes: c.addNodes.map(asProjectDevice) } : c));
  const applied = crawlChangesOn(base, pageId, changes);
  let next = applied.doc;

  // ---- where it goes --------------------------------------------------
  const drawn = next.pages.find((p) => p.id === pageId)!;
  const fresh = new Set(applied.added.map((n) => n.id));
  if (fresh.size > 0 && (asNew || keep.size > 0)) {
    // A new page is laid out whole. A narrowed drawing on a page that is
    // there is placed beside what it connects to: the run's own places
    // leave room for everything that was left out.
    let nodes = drawn.nodes;
    let sheet = drawn.canvas.sheetRect;
    if (asNew) {
      nodes = arrangeLayers(drawn.nodes, drawn.edges, fresh, page.canvas.nodeStyle).nodes;
      sheet = pageForContent(nodes);
    } else {
      const at = placeFresh(drawn.nodes, drawn.edges, fresh, page.canvas.nodeStyle);
      nodes = drawn.nodes.map((n) => (at.has(n.id) ? ({ ...n, position: at.get(n.id)!, data: { ...n.data, placedBy: 'layout' } } as TopoNode) : n));
    }
    next = { ...next, pages: next.pages.map((p) => (p.id === pageId ? { ...p, nodes, canvas: sheet === p.canvas.sheetRect ? p.canvas : { ...p.canvas, sheetRect: sheet } } : p)) };
  }
  next = { ...next, activePageId: pageId };

  const counts = { devices: applied.added.length, links: applied.links, updated: applied.updated, corrected: applied.corrected.links, folded: applied.corrected.folded };
  const changed = counts.devices + counts.links + counts.updated + counts.corrected > 0 || asNew;
  const what = changed
    ? `${[
        `drew ${plural(counts.devices, 'device', 'devices')} and ${plural(counts.links, 'link', 'links')}`,
        ...(counts.updated ? [`updated ${plural(counts.updated, 'device', 'devices')} already there with what the run read`] : []),
        ...(counts.corrected ? [`corrected ${plural(counts.corrected, 'link', 'links')} already there${counts.folded ? `, folding ${plural(counts.folded, 'drawn cable', 'drawn cables')} into the port-channel they belong to` : ''}`] : []),
      ].join(', and ')}.`
    : newer ? 'nothing was changed.' : 'already shows all of it; nothing was changed.';
  const kept = newer ? ` ${plural(newer, 'device was', 'devices were')} read again by a later run and ${newer === 1 ? 'stays' : 'stay'} as that run read ${newer === 1 ? 'it' : 'them'}.` : '';
  const left = page.nodes.filter((n) => unsure.has(n.id)).map((n) => `"${dataOf(n).label}" (met on port ${unsure.get(n.id)})`);
  const leftSaid = left.length
    ? ` Left as ${left.length === 1 ? 'it is' : 'they are'}: ${left.slice(0, 5).join(', ')}${left.length > 5 ? ` and ${left.length - 5} more` : ''}. The run met another name there, on another port than the project dials, which may be another device; the engineer can say so in the review of the run.`
    : '';
  const summary = `Page "${drawn.name}" (${asNew ? 'new, ' : ''}now in front), from ${args.runKind === 'crawl' ? 'crawl' : 'collection'} run ${args.run}: ${what}${kept}${narrowedTo}${leftSaid}${changed ? ' Undo in Corelens takes all of it back as one step. No checks were added.' : ''}`;
  return { ok: true, doc: changed ? next : doc, pageId, pageName: drawn.name, newPage: asNew, counts, changed, summary };
}
