/**
 * What the window around the canvas reads from the store.
 *
 * Every write to the store runs every mounted selector, and a component is
 * drawn again when its selector's answer is a different thing from the last.
 * The document, its pages and a page's list of devices are replaced on every
 * write to the page: a click that selects, a device let go, a letter typed.
 * A top bar, a dock or a page tab that takes one of those from its selector
 * is drawn again for each, with whatever it works out along the way, though
 * nothing it shows has changed.
 *
 * Each selector here answers with a number, a string, or a thing that is
 * handed back as it was while it says the same (`../lib/steady`), and works
 * its answer out once for each list it is asked about, not once for each
 * reader or each write.
 */
import { getNodesBounds } from '@xyflow/react';

import { deviceCredentialIds } from '../lib/credentialScope';
import { isVisible, layersOf } from '../lib/layers';
import { DEFAULT_PAGE, effectivePage, sameRect, type Rect } from '../lib/pageRect';
import { activePage, allEdges, allNodes } from '../lib/pages';
import { sameValues, steadyFrom, steadyList } from '../lib/steady';
import type { HealthStatus, Probe, ProbeRuntime } from '../types/domain';
import { checkedIds, countedByHealth, isDevice } from '../lib/deviceKind';

import type { ProjectPage, TopoEdge, TopoNode, useStore } from './store';

type State = ReturnType<typeof useStore.getState>;

const sameNumber = (a: number, b: number) => a === b;
const sameFlag = (a: boolean, b: boolean) => a === b;

/* What is selected on the open page. */

const selectedNodesOf = steadyFrom<TopoNode, readonly string[]>((nodes) => nodes.filter((n) => n.selected).map((n) => n.id), sameValues);
const selectedEdgesOf = steadyFrom<TopoEdge, readonly string[]>((edges) => edges.filter((e) => e.selected).map((e) => e.id), sameValues);
const pinnedOf = steadyFrom<TopoNode, number>((nodes) => nodes.filter((n) => (n.data as { placedBy?: string }).placedBy === 'hand').length, sameNumber);
const deviceSelectedOf = steadyFrom<TopoNode, boolean>((nodes) => nodes.some((n) => n.selected && isDevice(n)), sameFlag);
const anyDeviceOf = steadyFrom<TopoNode, boolean>((nodes) => nodes.some(isDevice), sameFlag);

/** The ids of the devices selected on the open page, in the page's order:
 *  the same array for as long as they are the same ones. */
export const selectedNodeIds = (s: State): readonly string[] => selectedNodesOf(activePage(s.doc).nodes);
/** The ids of the links selected on the open page. */
export const selectedEdgeIds = (s: State): readonly string[] => selectedEdgesOf(activePage(s.doc).edges);
/** How many devices are selected on the open page. */
export const selectedNodeCount = (s: State): number => selectedNodeIds(s).length;
/** How many devices of the open page were put where they are by hand. */
export const pinnedNodeCount = (s: State): number => pinnedOf(activePage(s.doc).nodes);
/** A device, and not a note, is selected on the open page. */
export const deviceSelected = (s: State): boolean => deviceSelectedOf(activePage(s.doc).nodes);
/** A link is selected on the open page. */
export const linkSelected = (s: State): boolean => selectedEdgeIds(s).length > 0;
/** Some page of the project has a device on it. */
export const anyDeviceDrawn = (s: State): boolean => anyDeviceOf(allNodes(s.doc));

/* The saved logins the devices name. */

const deviceLoginsOf = steadyFrom<TopoNode, readonly string[]>(deviceCredentialIds, sameValues);
/** The ids of the saved logins the devices of every page name: the same
 *  array for as long as they are the same ones. */
export const deviceLogins = (s: State): readonly string[] => deviceLoginsOf(allNodes(s.doc));

/* The pages, as the tabs show them. */

const namedPages = steadyList<ProjectPage>((a, b) => a.id === b.id && a.name === b.name);
/** The project's pages for a reader of their ids, names and order alone.
 *  The list may be an older one: nothing else of a page is to be read from it. */
export const pagesByName = (s: State): readonly Pick<ProjectPage, 'id' | 'name'>[] => namedPages(s.doc.pages);

/* The monitored objects, as a table of them reads them. */

const tableNodes = steadyList<TopoNode>((a, b) => a.id === b.id && a.type === b.type && a.data === b.data);
const tableEdges = steadyList<TopoEdge>((a, b) => a.id === b.id && a.source === b.source && a.target === b.target && a.data === b.data);
/** Every device and note of every page, for a reader of what each is and
 *  says, not of where it stands or whether it is selected. */
export const monitoredNodes = (s: State): readonly TopoNode[] => tableNodes(allNodes(s.doc));
/** Every link of every page, for a reader of its ends and what it says. */
export const monitoredEdges = (s: State): readonly TopoEdge[] => tableEdges(allEdges(s.doc));

const whatNodes = steadyList<TopoNode>((a, b) => a.id === b.id && a.type === b.type && a.data === b.data);
const whatEdges = steadyList<TopoEdge>((a, b) => a.id === b.id && a.source === b.source && a.target === b.target && a.data === b.data);
/** The open page's devices and notes for a reader of what each is and says:
 *  a legend, a count by kind. Not where one stands or whether it is selected. */
export const pageNodesAsDrawn = (s: State): readonly TopoNode[] => whatNodes(activePage(s.doc).nodes);
/** The open page's links for a reader of their ends and what each says. */
export const pageEdgesAsDrawn = (s: State): readonly TopoEdge[] => whatEdges(activePage(s.doc).edges);

/* Health, counted. */

export type HealthCounts = Readonly<Record<HealthStatus, number>>;
export interface HealthTally {
  /** Every device of every page, and each shape a check was put on: what
   *  the top bar's strip counts. A section, a boundary or a box nobody
   *  checks is not something that was not checked. */
  all: HealthCounts;
  /** The same less what is drawn and not a device (a section, a box, text):
   *  what the diagram's own summary counts. */
  devices: HealthCounts;
  /** How many that is. */
  deviceCount: number;
}
const noCounts = (): Record<HealthStatus, number> => ({ unknown: 0, healthy: 0, warning: 0, down: 0, disabled: 0, maintenance: 0 });
const sameCounts = (a: HealthCounts, b: HealthCounts) =>
  a.unknown === b.unknown && a.healthy === b.healthy && a.warning === b.warning && a.down === b.down && a.disabled === b.disabled && a.maintenance === b.maintenance;

let tallied: { nodes: readonly TopoNode[]; probes: readonly Probe[]; runtime: Map<string, ProbeRuntime>; session: State['session']; tally: HealthTally } | null = null;

/** The devices of every page counted by health. Counted once for a given
 *  set of devices, checks, results and session, and each part handed back as
 *  it was while its numbers are the same. */
export function healthTally(s: State): HealthTally {
  const nodes = allNodes(s.doc);
  const was = tallied;
  if (was && was.nodes === nodes && was.probes === s.doc.probes && was.runtime === s.runtime && was.session === s.session) return was.tally;
  const all = noCounts();
  const devices = noCounts();
  let deviceCount = 0;
  const checked = checkedIds(s.doc.probes);
  for (const n of nodes) {
    if (!countedByHealth(n, checked)) continue;
    const status = s.nodeStatus(n.id);
    all[status] += 1;
    if (!isDevice(n)) continue;
    devices[status] += 1;
    deviceCount += 1;
  }
  const keptAll = was && sameCounts(was.tally.all, all) ? was.tally.all : all;
  const keptDevices = was && sameCounts(was.tally.devices, devices) ? was.tally.devices : devices;
  const tally: HealthTally =
    was && keptAll === was.tally.all && keptDevices === was.tally.devices && was.tally.deviceCount === deviceCount
      ? was.tally
      : { all: keptAll, devices: keptDevices, deviceCount };
  tallied = { nodes, probes: s.doc.probes, runtime: s.runtime, session: s.session, tally };
  return tally;
}
/** What the top bar's health strip counts. */
export const healthCounts = (s: State): HealthCounts => healthTally(s).all;
/** What the diagram's own summary counts. */
export const deviceHealthCounts = (s: State): HealthCounts => healthTally(s).devices;
/** How many devices the project has drawn. */
export const deviceCount = (s: State): number => healthTally(s).deviceCount;

let keyed: { nodes: readonly TopoNode[]; probes: readonly Probe[]; runtime: Map<string, ProbeRuntime>; session: State['session']; key: string } | null = null;
/** The health of each device of the open page, in the page's order, as one
 *  string: a different one exactly when some device's health is. */
export function pageHealthKey(s: State): string {
  const nodes = activePage(s.doc).nodes;
  const was = keyed;
  if (was && was.nodes === nodes && was.probes === s.doc.probes && was.runtime === s.runtime && was.session === s.session) return was.key;
  let key = '';
  // Two letters tell the six apart.
  for (const n of nodes) key += n.type === 'note' ? '--' : s.nodeStatus(n.id).slice(0, 2);
  keyed = { nodes, probes: s.doc.probes, runtime: s.runtime, session: s.session, key };
  return key;
}

/* The sheet and what stands on it. */

const sheets = new WeakMap<readonly TopoNode[], { canvas: ProjectPage['canvas']; rect: Rect }>();
let lastSheet: Rect | null = null;
/** The open page's sheet as it is drawn: what was kept for it, grown to
 *  hold whatever of the view in sight stands past its edge. The same
 *  rectangle for as long as it has the same place and size. */
export function drawnSheet(s: State): Rect {
  const page = activePage(s.doc);
  const known = sheets.get(page.nodes);
  if (known && known.canvas === page.canvas) return known.rect;
  const stored = page.canvas.sheetRect;
  let rect: Rect;
  if (!(page.canvas.growPage ?? true)) rect = stored ?? DEFAULT_PAGE;
  else {
    const layers = layersOf(page.canvas.layers);
    // Only the devices of the views in sight hold the sheet open.
    const shown = layers.some((l) => !l.visible) ? page.nodes.filter((n) => isVisible((n.data as { layers?: string[] }).layers, layers)) : page.nodes;
    rect = effectivePage(stored, shown);
  }
  const out = lastSheet && sameRect(lastSheet, rect) ? lastSheet : rect;
  lastSheet = out;
  sheets.set(page.nodes, { canvas: page.canvas, rect: out });
  return out;
}

type Bounds = ReturnType<typeof getNodesBounds> | null;
const boundsOf = steadyFrom<TopoNode, Bounds>(
  (nodes) => (nodes.length ? getNodesBounds(nodes as TopoNode[]) : null),
  (a, b) => a === b || (a !== null && b !== null && a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height),
);
/** The box round everything on the open page, or null for an empty one. */
export const pageBounds = (s: State): Bounds => boundsOf(activePage(s.doc).nodes);
