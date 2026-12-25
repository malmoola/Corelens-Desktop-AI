/**
 * What one link and one device read from the store, each in a single
 * selector.
 *
 * Every write to the store runs every mounted selector. A link used to hold
 * sixteen of its own and a device fourteen, each finding the active page
 * again, so one write on a page of 500 devices and 2,000 links ran about
 * 39,000 of them. Here each reader has one, compared field by field
 * (`useSameFields`), so a write it does not care about returns an object equal
 * to the last one and nothing re-renders.
 *
 * Everything returned is either a primitive or an object the store already
 * keeps stable — a probe's result, the page's filled shapes — so an
 * unrelated write leaves every field identical. A link's two devices are
 * read down to the few values it draws from them, never handed over whole:
 * a note typed on a device gives it a new node object, and that must not
 * re-render every link on it.
 */
import { decidingProbe } from '../health/evaluate';
import { filledShapes, type FilledShape } from '../lib/backdrop';
import { linkCountsOf, CROWDED_LINKS } from '../lib/linkCounts';
import { stepAlong } from '../lib/linkStyle';
import { worstStatus } from '../lib/bundles';
import { canvasShapeOf } from '../lib/linkLayout';
import { activePage, pageNodeById } from '../lib/pages';
import { nameBlockHeight, statusRoom } from '../lib/portLabels';
import { resultOf } from '../lib/probeWords';
import type { DeviceNodeData } from '../types/domain';
import { BLUEPRINT_THEME, blueprintKind, colouringFor, groundFor, type LinkEnd } from '../themes/blueprint-classic';
import { useRef } from 'react';

import { probesOf, useStore, type TopoNode } from './store';

type State = ReturnType<typeof useStore.getState>;

/** Two flat objects with the same keys hold the same values. What `shallow`
 *  from zustand answers for these views, without building two Maps of their
 *  entries for each comparison: the views have a fixed set of keys, and with
 *  a selector for every link and device run on each store write, the Maps
 *  were most of what a write cost while monitoring results arrived. */
export function sameFields(a: object, b: object): boolean {
  if (a === b) return true;
  const x = a as Record<string, unknown>;
  const y = b as Record<string, unknown>;
  let n = 0;
  for (const k in x) {
    if (!Object.is(x[k], y[k])) return false;
    n++;
  }
  for (const k in y) {
    if (!Object.prototype.hasOwnProperty.call(x, k)) return false;
    n--;
  }
  return n === 0;
}

/** A selector whose result is handed back as the last one while its fields
 *  are the same (`useShallow`, compared with `sameFields`), so a write that
 *  leaves them alone re-renders nothing. */
export function useSameFields<T extends object>(select: (s: State) => T): (s: State) => T {
  const prev = useRef<T | undefined>(undefined);
  return (s) => {
    const next = select(s);
    if (prev.current !== undefined && sameFields(prev.current, next)) return prev.current;
    prev.current = next;
    return next;
  };
}

const NO_FILLS: readonly FilledShape[] = [];
/** The page's filled shapes, the same array for as long as what they are
 *  is the same: a device moved or selected gives the page a new node list,
 *  and without this every labelled link would re-render for it. */
const stableFills = new WeakMap<readonly TopoNode[], readonly FilledShape[]>();
let lastFills: readonly FilledShape[] = NO_FILLS;
function fillsOf(nodes: readonly TopoNode[]): readonly FilledShape[] {
  const hit = stableFills.get(nodes);
  if (hit) return hit;
  const now = filledShapes(nodes);
  const same =
    now.length === lastFills.length &&
    now.every((f, i) => {
      const was = lastFills[i]!;
      return f.x === was.x && f.y === was.y && f.w === was.w && f.h === was.h && f.fill === was.fill;
    });
  const out = now.length === 0 ? NO_FILLS : same ? lastFills : now;
  lastFills = out;
  stableFills.set(nodes, out);
  return out;
}

/** What a link is, as far as reading the store goes. */
export interface LinkAsk {
  id: string;
  source: string;
  target: string;
  /** A leader is an annotation: it takes no part in a traced path. */
  leader: boolean;
  /** It has port chips, which crowd round a busy device. */
  portChips: boolean;
  /** It has a label of any kind, which takes its ink from what it lies on. */
  labelled: boolean;
  /** Parallel links folded into this one line: it takes the worst of them. */
  members?: readonly string[];
}

/** What a link draws from one of its devices. `nameBlock` is the height of
 *  the name hanging under a round glyph and `boxBottom` the foot of its box,
 *  both null for anything that is not a round glyph (or is missing). */
function endOf(page: ReturnType<typeof activePage>, id: string, nodeStyle: 'glyph' | 'card') {
  const n = pageNodeById(page, id);
  const shape = n ? canvasShapeOf(nodeStyle)(n) : null;
  const round = Boolean(n && shape?.round);
  return {
    selected: Boolean(n?.selected),
    nameBlock: round ? nameBlockHeight(n!.data as DeviceNodeData) : null,
    statusRoom: round ? statusRoom(n!.data as DeviceNodeData) : 0,
    boxBottom: round ? shape!.y + shape!.h : null,
  };
}

/** Each end of a link as Blueprint Classic sees it. */
function blueprintEnds(page: ReturnType<typeof activePage>, source: string, target: string): [LinkEnd, LinkEnd] {
  const end = (id: string): LinkEnd => {
    const n = pageNodeById(page, id);
    const d = n?.type === 'device' ? (n.data as DeviceNodeData) : null;
    return d ? { kind: blueprintKind(d.deviceType, d.role, d.label), deviceType: d.deviceType } : { kind: null, deviceType: '' };
  };
  return [end(source), end(target)];
}

export function linkViewOf(s: State, ask: LinkAsk) {
  const page = activePage(s.doc);
  const counts = ask.portChips ? linkCountsOf(page.edges) : null;
  const liveProbe = probesOf(s.doc.probes, ask.id).find((p) => p.enabled);
  const nodeStyle = page.canvas.nodeStyle ?? 'glyph';
  const from = endOf(page, ask.source, nodeStyle);
  const to = endOf(page, ask.target, nodeStyle);
  const theme = s.settings.canvasTheme;
  // What is at each end, for the theme that colours a link by what it joins.
  const ends = theme === BLUEPRINT_THEME ? blueprintEnds(page, ask.source, ask.target) : null;
  return {
    reduceMotion: s.settings.reduceMotion,
    ground: groundFor(theme, s.settings.ground),
    theme,
    sourceKind: ends?.[0].kind ?? null,
    sourceType: ends?.[0].deviceType ?? '',
    targetKind: ends?.[1].kind ?? null,
    targetType: ends?.[1].deviceType ?? '',
    nodeStyle,
    jumpsEnabled: page.canvas.lineJumps ?? true,
    sourceSelected: from.selected,
    sourceNameBlock: from.nameBlock,
    sourceBoxBottom: from.boxBottom,
    sourceStatusRoom: from.statusRoom,
    targetSelected: to.selected,
    targetNameBlock: to.nameBlock,
    targetBoxBottom: to.boxBottom,
    targetStatusRoom: to.statusRoom,
    status: ask.members ? worstStatus(ask.members.map((m) => s.linkStatus(m))) : s.linkStatus(ask.id),
    along: ask.leader ? 0 : stepAlong(s.canvasPath, ask.id, ask.members),
    sourceCrowded: counts ? (counts.get(ask.source) ?? 0) > CROWDED_LINKS : false,
    targetCrowded: counts ? (counts.get(ask.target) ?? 0) > CROWDED_LINKS : false,
    picked:
      s.selectedEdgeId === ask.id
        ? ('link' as const)
        : s.selectedNodeId === ask.source
          ? ('source' as const)
          : s.selectedNodeId === ask.target
            ? ('target' as const)
            : null,
    fills: ask.labelled ? fillsOf(page.nodes) : NO_FILLS,
    live: liveProbe ? s.runtime.get(liveProbe.id) : undefined,
  };
}
export type LinkView = ReturnType<typeof linkViewOf>;

export function deviceViewOf(s: State, id: string) {
  const page = activePage(s.doc);
  const probes = probesOf(s.doc.probes, id);
  // The probe whose result the hover card shows: the one the device's
  // state is read from.
  const deciding = decidingProbe(probes, s.runtime);
  const live = deciding ? s.runtime.get(deciding.id) : undefined;
  // A diagnosis's rings, badges and path are not printed, so neither is
  // the fading of what it does not mark: on paper it would only look as if
  // the drawing were broken.
  const lit = s.printing && s.highlightOwner === 'diagnosis' ? null : s.canvasHighlight;
  return {
    status: s.nodeStatus(id),
    running: s.session.state === 'running',
    nodeStyle: page.canvas.nodeStyle ?? 'glyph',
    glyphVariant: page.canvas.glyphVariant ?? 'outline',
    ground: groundFor(s.settings.canvasTheme, s.settings.ground),
    theme: s.settings.canvasTheme,
    editingNow: s.editingNodeId === id,
    hit: lit ? lit.has(id) : false,
    dimmed: lit ? !lit.has(id) : false,
    colourBy: colouringFor(s.settings.canvasTheme, page.canvas.colourBy),
    links: linkCountsOf(page.edges).get(id) ?? 0,
    live,
    // Its last result, with the check named where it is not the primary one.
    result: resultOf(deciding, probes, live?.lastSummary ?? ''),
  };
}
export type DeviceView = ReturnType<typeof deviceViewOf>;

/** A glow is drawn by filter for no more selected links than this. */
export const GLOW_LINKS = 6;
let glowFor: { edges: readonly { selected?: boolean }[]; many: boolean } | null = null;
/**
 * Whether more links are selected on the page than are each drawn with a
 * glow of their own.
 *
 * A selected link glows: a soft shadow in its own colour, which the browser
 * draws by painting the link's whole box apart and blurring it. For one
 * link, or a few, that is nothing. A box drawn over a site selects every
 * link on what it catches, and a few dozen of those boxes, each as large as
 * its link is long, were the frames of 100 to 150 ms when a selection box
 * was let go. Past this many, each selected link is drawn with a wider,
 * translucent copy of its line instead, which costs a stroke.
 *
 * Counted once for each list of links the page has had, however many links
 * ask.
 */
export function manyLinksSelected(s: State): boolean {
  const edges = activePage(s.doc).edges;
  if (glowFor?.edges !== edges) {
    let n = 0;
    for (const e of edges) {
      if (e.selected && ++n > GLOW_LINKS) break;
    }
    glowFor = { edges, many: n > GLOW_LINKS };
  }
  return glowFor.many;
}
