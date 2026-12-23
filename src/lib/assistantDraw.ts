/**
 * A discovery run drawn on a page at the assistant's asking, worked out
 * before anything is changed.
 *
 * The run is drawn by what the review of a crawl uses, in the same order:
 * the topology built against what the page already holds, the changes
 * reconciled, and only additions and updates the review would offer ticked
 * applied. Nothing is removed and nothing is moved: a device a run did not
 * see is not evidence it left the network. The whole run, only the devices
 * named, or a device and what it saw (`narrowSource.ts`).
 *
 * A device the project already holds on another page is drawn here as that
 * device, with what the project knows of it (its name, its login), not as a
 * stranger of the same name.
 *
 * Pure: a document and a run in, a document out. No check is added.
 */
import { arrangeLayers, placeFresh } from './assistantDiagram';
import { crawlChangesOn } from './crawlApply';
import { deviceOfNode, knownDevices, preferredDrawing, resolveDevice, type KnownDevice } from './deviceNames';
import { narrowRows, runRows } from './narrowSource';
import { pageForContent } from './pageRect';
import { withNewPage } from './pages';
import { reconcile } from './reconcile';
import { keptIdentities, reviewable } from './reviewFilter';
import { buildTopology, identitiesOfNode, type TopologySource } from './topology';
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
      counts: { devices: number; links: number; updated: number };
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
  source: TopologySource,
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
    existingNodes: page.nodes,
    existingEdges: page.edges,
    checks: doc.probes,
    views: { physical: layer('physical'), logical: layer('logical') },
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
    const mine = { ...(preferredDrawing(hit).node.data as Record<string, unknown>) };
    delete mine.groupId;
    delete mine.rackU;
    delete mine.placedBy;
    // The lock is the other drawing's: this one has not been placed yet.
    delete mine.locked;
    // What the project says of it stands; the run fills in what it lacks.
    return { ...n, data: { ...n.data, ...mine } } as TopoNode;
  };
  const changes = reviewable(reconcile({ page, topo, devices: source.devices, inScope: null }), page, topo, keep)
    .filter((c) => (c.kind === 'added' || c.kind === 'changed') && c.accept)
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
      nodes = arrangeLayers(drawn.nodes, drawn.edges, fresh).nodes;
      sheet = pageForContent(nodes);
    } else {
      const at = placeFresh(drawn.nodes, drawn.edges, fresh);
      nodes = drawn.nodes.map((n) => (at.has(n.id) ? ({ ...n, position: at.get(n.id)!, data: { ...n.data, placedBy: 'layout' } } as TopoNode) : n));
    }
    next = { ...next, pages: next.pages.map((p) => (p.id === pageId ? { ...p, nodes, canvas: sheet === p.canvas.sheetRect ? p.canvas : { ...p.canvas, sheetRect: sheet } } : p)) };
  }
  next = { ...next, activePageId: pageId };

  const counts = { devices: applied.added.length, links: applied.links, updated: applied.updated };
  const changed = counts.devices + counts.links + counts.updated > 0 || asNew;
  const what = changed
    ? `drew ${plural(counts.devices, 'device', 'devices')} and ${plural(counts.links, 'link', 'links')}${counts.updated ? `, and updated ${plural(counts.updated, 'device', 'devices')} already there with what the run read` : ''}.`
    : 'already shows all of it; nothing was changed.';
  const summary = `Page "${drawn.name}" (${asNew ? 'new, ' : ''}now in front), from ${args.runKind === 'crawl' ? 'crawl' : 'collection'} run ${args.run}: ${what}${narrowedTo}${changed ? ' Undo in Corelens takes all of it back as one step. No checks were added.' : ''}`;
  return { ok: true, doc: changed ? next : doc, pageId, pageName: drawn.name, newPage: asNew, counts, changed, summary };
}
