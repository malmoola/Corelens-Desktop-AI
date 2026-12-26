/**
 * The part of the canvas that a drag moves: React Flow, the devices and
 * links it is handed, and the link layout worked out from them.
 *
 * While a device is dragged the page is drawn from a copy of its devices
 * held here, and the document is written once, on release (see
 * src/state/dragOverlay.ts). Every frame of a drag renders this component
 * and nothing around it: what the canvas works out from the page's shape
 * (what a filter lights, what a fold hides, the names, what is drawn) is
 * worked out by the canvas from the document and handed in, and the
 * overlays inside React Flow are handed in as one element made by the
 * canvas, which React does not render again while it is the same element.
 * An overlay that follows a drag (the chips, the alignment guides) reads the
 * drag overlay itself.
 */
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type CSSProperties, type MutableRefObject, type ReactNode } from 'react';
import {
  applyNodeChanges,
  ReactFlow,
  useReactFlow,
  useStore as useFlowStore,
  useStoreApi,
  ConnectionMode,
  SelectionMode,
  type EdgeChange,
  type NodeChange,
} from '@xyflow/react';

import { t } from '../i18n';
import { DeviceNode } from './nodes/DeviceNode';
import { NoteNode } from './nodes/NoteNode';
import { LiveEdge } from './edges/LiveEdge';
import { LinkBands } from './edges/LinkBands';
import { setChipLabels, setChipObstacles } from './edges/chipRegistry';
import { foldsOf, isFoldId, type Fold } from '../lib/bundles';
import { useFoldView } from '../state/foldView';
import { foldOpening } from '../lib/diagnosisOverlay';
import type { LinkLayout } from '../lib/linkLayout';
import { openAttribution } from '../lib/externalLink';
import { isCollapsed, type CollapsedView } from '../lib/collapse';
import { pageViewNodes } from '../lib/pageView';
import { canvasShapeOf, newRouteCache, nextLayoutPass, nextRoutes, type LayoutPass } from '../lib/linkLayout';
import { obstaclesFor } from '../lib/avoidRoute';
import { notifyLinkLayout, setLabelShifts, setLinkLayout } from '../state/linkLayoutStore';
import { CULL_MIN_NODES, linksLeavingTheirEnds, sizeHints, type StrayLink } from '../lib/flowCull';
import { FAR_VIEW_MIN, farAsked, nearestInWindow } from '../lib/farView';
import { useFarView } from '../state/farView';
import { slidePans } from '../lib/panSlide';
import { FarView } from './FarView';
import { StrayLinks } from './edges/StrayLinks';
import { LinksInSightOnly } from './edges/manyLinks';
import { labelObstacles, labelSpots, lineOf, placeLabels, sceneOf, type LabelShift, type LabelSpot, type LineCache, type Rect, type SpotCache } from '../lib/linkLabels';
import { checkedIds } from '../lib/deviceKind';
import { chipObstacles, nameBlockHeight, statusRoom } from '../lib/portLabels';
import { nameRooms, nameScale } from '../lib/nameRoom';
import { setNameRooms } from './nodes/nameGrowth';
import { setAreaCaptions } from './nodes/areaCaptions';
import { captionPlace } from '../lib/areaCaption';
import { BLUEPRINT_NAME_WRAP, BLUEPRINT_THEME } from '../themes/blueprint-classic';
import { boundaryTitle } from '../lib/boundaries';
import { portScale, subscribePortScale } from './edges/portScale';
import { alignmentFor, spacingHint, type Box, type Guide } from '../lib/alignment';
import { isEditable, layersOf } from '../lib/layers';
import { foldsNow, moveNodes, useStore, type ProjectPage, type TopoEdge, type TopoNode } from '../state/store';
import { activePage, pageNodeById } from '../lib/pages';
import { edgeAriaLabel, nodeAriaLabel } from '../lib/ariaLabels';
import { DEVICE_LABEL } from './icons';
import { backdropFills, labelInkOn } from '../lib/backdrop';
import { stackLevels } from '../lib/drawOrder';
import { sameItems, useSteady } from '../lib/useSteady';
import { useDragOverlay } from '../state/dragOverlay';
import { snapUnguided } from '../lib/gridSnap';
import { snapStep } from '../lib/gridScale';
import { ViewportPortal } from './flowLayers';
import type { DeviceNodeData, DeviceType } from '../types/domain';

const nodeTypes = { device: DeviceNode, note: NoteNode };
const edgeTypes = { live: LiveEdge };
/** The keys that add to a selection: Control, and a Mac's Command. A list of
 *  its own so React Flow is handed the same one on every draw. */
const MULTI_SELECT_KEYS = ['Control', 'Meta'];
/* The rest of what React Flow is given as an object or a list, made once.
   It compares its props by reference on every render, and copies most of
   them into its own store when they differ: written inline, each was a
   store update on every frame of a drag, running every subscriber again
   for every device and link on the page. canvasProps.test.ts holds this. */
/** The middle button pans; the left draws a selection box. */
const PAN_BUTTONS = [1];
const DEFAULT_EDGE_OPTIONS = { type: 'live' };

/** A click names the object for the inspector, unless the click was the
 *  one that took it out of the selection (Ctrl or Shift on a selected
 *  object): then the marks have already said who is left, and naming the
 *  object just let go would show it, and delete it, unselected. */
function nameClicked(event: React.MouseEvent, nodeId: string | null, edgeId: string | null): void {
  // A folded site's box is several devices and none of them: what it holds
  // is marked, and there is no one object to name.
  if (nodeId && isCollapsed(nodeId)) return;
  const st = useStore.getState();
  const page = activePage(st.doc);
  const marked = nodeId ? page.nodes.find((n) => n.id === nodeId)?.selected : page.edges.find((x) => x.id === edgeId)?.selected;
  if (!marked && (event.ctrlKey || event.metaKey || event.shiftKey)) return;
  st.select(nodeId, edgeId);
}
const onNodeClick = (event: React.MouseEvent, n: TopoNode) => nameClicked(event, n.id, null);
const onEdgeClick = (event: React.MouseEvent, e: TopoEdge) => {
  // A click on parallel links folded into one opens them.
  if (isFoldId(e.id)) {
    useFoldView.getState().openFold(e.id);
    return;
  }
  nameClicked(event, null, e.id);
};
const NO_FOLDS: Fold[] = [];
/* What React Flow holds of a page drawn far: nothing. */
const NO_LEVELS: ReturnType<typeof stackLevels> = { nodes: [], links: 0 };
const NO_FILLS: Map<string, string> = new Map();
const NO_NODES: TopoNode[] = [];
const NO_EDGES: TopoEdge[] = [];
const NO_STRAYS: readonly StrayLink[] = [];
const NO_LAYOUT: Map<string, LinkLayout> = new Map();
/** How long a pass over the page may look for routed links' ways round
 *  devices before it leaves the rest for the frames after it: a page being
 *  opened or edited, the pass straight after a drop, and each frame's turn
 *  at what waits. In milliseconds. */
const ROUTE_MS = 40;
const ROUTE_MS_AFTER_DROP = 6;
const ROUTE_MS_A_FRAME = 5;
const NO_SHIFTS: Map<string, LabelShift> = new Map();
const NONE_YET: ReadonlySet<string> = new Set();
/** How many devices the elements take back in the first frame of a
 *  handover, and the most in any one. Each frame takes as many as the last
 *  one left time for. */
const HANDOVER_FIRST = 10;
const HANDOVER_MOST = 120;
/** How far round what changed labels are looked at again: a label and its
 *  places beside the line reach this far from the link. */
const REACH = 220;

const boxOf = (n: TopoNode): Box => ({
  id: n.id,
  x: n.position.x,
  y: n.position.y,
  w: n.width ?? n.measured?.width ?? 168,
  h: n.height ?? n.measured?.height ?? 92,
});

/** What the canvas works out from the page's shape, which a drag does not
 *  change: the same answer on every frame of one. */
export interface CanvasStructure {
  /** The page as looked at, from the document (see `pageView`). */
  view: CollapsedView;
  /** The devices of `view` that are drawn: less what a filter set to hide
   *  takes off and what a folded fan holds. */
  shown: TopoNode[];
  /** The ids of `shown`. */
  drawn: ReadonlySet<string>;
  /** What can be selected: `drawn`, and what is folded away behind it. */
  reach: ReadonlySet<string>;
  /** What the filter or focus leaves lit; null when nothing is dimmed. */
  lit: Set<string> | null;
  /** The filter takes what it does not match off the page. */
  hiding: boolean;
  /** The devices whose fan is folded, by hand or by the zoom. */
  collapsed: readonly string[];
  /** What a device's fan holds. */
  folder: (id: string) => Set<string>;
  /** Each object's name, for a link's spoken label. */
  names: Map<string, string>;
}

export interface CanvasFlowProps {
  page: ProjectPage;
  structure: CanvasStructure;
  folded: Set<string>;
  printing: boolean;
  /** Space is held: a drag on the pane pans rather than selects. */
  panning: boolean;
  wheelMode: 'zoom' | 'scroll';
  /** Alt is down: the guides stand down and the grid snap is inverted. */
  altDown: MutableRefObject<boolean>;
  /** Guides may be drawn: a device drag is held. */
  guidesLive: MutableRefObject<boolean>;
  /** React Flow has a device, or a selection of them, in a drag. */
  dragHeld: MutableRefObject<boolean>;
  /** The view a large page opens at has not been set: nothing of it is
   *  drawn until it has, so that what the view folds away or draws far is
   *  never drawn as elements first. */
  opening: boolean;
  /** Told when the pane has a size and the page something on it: sets the
   *  view the page opens at, once. */
  onOpen: () => void;
  /** The page is drawn as elements however large or far out: something is
   *  drawn over it that reads the elements' places. */
  farOff: boolean;
  onEdgeDoubleClick: (event: React.MouseEvent, edge: TopoEdge) => void;
  onPaneClick: () => void;
  onNodeContextMenu: (event: React.MouseEvent, node: TopoNode) => void;
  onEdgeContextMenu: (event: React.MouseEvent, edge: TopoEdge) => void;
  onSelectionContextMenu: (event: React.MouseEvent, nodes: TopoNode[]) => void;
  onPaneContextMenu: (event: MouseEvent | React.MouseEvent) => void;
  /** What is drawn inside React Flow over the diagram, made by the canvas. */
  children: ReactNode;
}

/** The alignment guides for the device being dragged, in the page's own
 *  coordinates. */
export const AlignmentGuides = memo(function AlignmentGuides() {
  const guides = useDragOverlay((s) => s.guides);
  return (
    <ViewportPortal>
      {/* A guide shorter than a device is a dot, not a line to align to. */}
      {/* Keyed by place in the list: two guides can be the same line (a
          middle lined up with and an even gap ending on it), and two
          children with one key were each left on the canvas after the
          drag, a line nothing takes away. */}
      {guides.filter((g) => g.to - g.from >= 4).map((g, i) => (
        <div
          key={i}
          className={`cv-guide is-${g.orientation}`}
          style={
            g.orientation === 'vertical'
              ? { left: g.at, top: g.from, height: g.to - g.from }
              : { top: g.at, left: g.from, width: g.to - g.from }
          }
        />
      ))}
    </ViewportPortal>
  );
});

export const CanvasFlow = memo(function CanvasFlow({
  page: pg,
  structure,
  folded,
  printing,
  panning,
  wheelMode,
  altDown,
  guidesLive,
  dragHeld,
  opening,
  onOpen,
  farOff,
  onEdgeDoubleClick,
  onPaneClick,
  onNodeContextMenu,
  onEdgeContextMenu,
  onSelectionContextMenu,
  onPaneContextMenu,
  children,
}: CanvasFlowProps) {
  const rf = useReactFlow();
  const flowStore = useStoreApi();
  // While the view is panned or zoomed by hand, a sheet covers the pane
  // (`data-moving` in styles.css). The browser finds what is under the
  // pointer for every move and wheel event, and again after every frame
  // that moved the drawing; over a page of thousands of devices, links and
  // labels each search took as long as the rest of the frame. The sheet is
  // on top, so each search ends at it. Set on the element directly: the
  // canvas does not render for it. A move made by the program (fit, zoom
  // to selection) has no event and is left alone.
  // A move the program makes over time (a glide to a device, a fit with a
  // duration) is marked too, by another name: nothing covers the pane for
  // it, but a page drawn far is not handed back to the elements until the
  // glide has landed.
  const onMoveStart = useCallback(
    (event: MouseEvent | TouchEvent | null) => {
      flowStore.getState().domNode?.setAttribute(event ? 'data-moving' : 'data-gliding', event?.type === 'wheel' ? 'wheel' : '');
    },
    [flowStore],
  );
  // The end of a scroll or a drag is told up to 150 ms late, and a wheel's
  // zoom ends as late, when the next drag or scroll may already be under
  // way: it then took away that one's marks, React Flow's own `dragging`
  // with them, and the rest of it was painted as if nothing were being
  // moved. So each step by hand puts back what is missing. Its own end
  // always follows, and takes them away.
  const onMove = useCallback(
    (event: MouseEvent | TouchEvent | null) => {
      if (!event) return;
      const { domNode, paneDragging } = flowStore.getState();
      if (!domNode?.hasAttribute('data-moving')) onMoveStart(event);
      if (event.type === 'mousemove' && !paneDragging) flowStore.setState({ paneDragging: true });
    },
    [flowStore, onMoveStart],
  );
  const onMoveEnd = useCallback(() => {
    const el = flowStore.getState().domNode;
    el?.removeAttribute('data-moving');
    el?.removeAttribute('data-gliding');
  }, [flowStore]);

  // Whether the page is drawn far (lib/farView.ts): on one canvas, React
  // Flow holding none of it. Asked of the view as this renders, so a page
  // that should be drawn far is never first drawn as elements; let go of
  // only once the view has come to rest (`held`, which the zoom bands
  // release), so that the elements come back at the end of a zoom and not
  // in the middle of it.
  const large = structure.view.nodes.length >= FAR_VIEW_MIN;
  const farAllowed = large && !printing && !farOff;
  const held = useFarView((s) => s.held);
  const wanted = useFlowStore(
    (s) => farAllowed && farAsked(true, structure.shown, { x: s.transform[0], y: s.transform[1], zoom: s.transform[2] }, s.width, s.height, useFarView.getState().held),
  );
  const far = opening || (farAllowed && (wanted || held));
  useLayoutEffect(() => {
    useFarView.getState().setFar(far && !opening);
  }, [far, opening]);
  useEffect(() => () => useFarView.getState().setFar(false), []);
  // The view the page opens at, set once the pane has a size and the page
  // something to show; the canvas gives it once.
  const hasSomething = structure.view.nodes.length > 0;
  const sized = useFlowStore((s) => s.panZoom !== null && s.width > 0 && s.height > 0);
  useEffect(() => {
    if (!sized || !(opening || hasSomething)) return;
    onOpen();
  }, [opening, hasSomething, sized, onOpen]);
  // The elements taking the page back: the devices handed over so far,
  // nearest the middle of the window first, a few more each frame. The far
  // view goes on drawing the rest until all the window shows is handed
  // over; then React Flow is given the whole page, and keeps elements for
  // what is in sight as it does on any large page.
  const [handed, setHanded] = useState<ReadonlySet<string> | null>(null);
  const [farWas, setFarWas] = useState(far);
  if (farWas !== far) {
    setFarWas(far);
    setHanded(!far && farAllowed ? NONE_YET : null);
  }
  // While a drag is in flight the canvas draws from its own copy of the
  // page's nodes, and the document is written once, on release — see
  // src/state/dragOverlay.ts for why. The ref holds the objects where the
  // drag has them; the state, the page as looked at from them (a folded
  // group's box where what it holds now is), worked out once a frame.
  const [dragShown, setDragShown] = useState<TopoNode[] | null>(null);
  const dragNodesRef = useRef<TopoNode[] | null>(null);

  // What a frame of a drag works the page out with, read as the frame
  // arrives: the views, the folds, and where each folded box stands before
  // the drag, so a box the drag carries can be told from one it leaves.
  const layers = pg.canvas.layers;
  const boxes = useMemo(
    () => new Map(structure.view.nodes.filter((n) => isCollapsed(n.id)).map((n) => [n.id, n.position])),
    [structure.view.nodes],
  );
  const reach = structure.reach;
  const lookedAt = useRef({ layers, folded, printing, boxes, reach });
  useLayoutEffect(() => {
    lookedAt.current = { layers, folded, printing, boxes, reach };
  }, [layers, folded, printing, boxes, reach]);

  // The page as looked at. Out of a drag it is the canvas's own; in one,
  // its objects are where the drag has them, and its links, which a drag
  // does not change, are the canvas's: React Flow is handed the same links
  // on every frame.
  const view = useMemo<CollapsedView>(
    () => (dragShown ? { nodes: dragShown, edges: structure.view.edges } : structure.view),
    [dragShown, structure.view],
  );

  // Where every link meets its devices and the track its middle run takes:
  // one pass over the page, as it is being drawn. Set while rendering, so a
  // link mounting in this same pass finds its entry; the links already on the
  // page are told once this render has committed, and only those whose entry
  // changed re-render.
  const nodeStyle = pg.canvas.nodeStyle ?? 'glyph';
  const routeCache = useRef(newRouteCache());
  // A selection keeps the layout; a frame of a drag, and its drop, lay out
  // only the links with an end on what it moves; the full pass follows the
  // drop once it is on screen (`settle`). See `nextLayoutPass`.
  const laidOut = useRef<LayoutPass<TopoNode, TopoEdge> | null>(null);
  const dragging = dragShown !== null;
  const [settle, setSettle] = useState(0);
  const isDrawn = structure.drawn;
  const linkLayout = useMemo(() => {
    void settle;
    // Drawn far, no link is laid out: each is a line between two blocks.
    if (far) return laidOut.current?.layout ?? NO_LAYOUT;
    // The ways round devices are looked for only as long as the pass can
    // spare: straight after a drop the page is in the hand again at once.
    // What is left waits for the turns below.
    const began = performance.now();
    const spare = laidOut.current?.dropped ? ROUTE_MS_AFTER_DROP : ROUTE_MS;
    const opts = {
      shapeOf: canvasShapeOf(nodeStyle),
      // What a filter hides or a fold holds is in no link's way.
      drawn: isDrawn,
      obstacles: () => obstaclesFor(view.nodes.filter((n) => isDrawn.has(n.id))),
      routes: routeCache.current,
      search: () => performance.now() - began < spare,
    };
    laidOut.current = nextLayoutPass(laidOut.current, view.nodes, view.edges, nodeStyle, dragging, opts);
    return laidOut.current.layout;
  }, [view.nodes, view.edges, isDrawn, nodeStyle, dragging, settle, far]);
  // A drop drawn against the last full pass is laid out in full once it is
  // on screen.
  useEffect(() => {
    if (!laidOut.current?.dropped) return;
    const timer = window.setTimeout(() => setSettle((n) => n + 1), 0);
    return () => window.clearTimeout(timer);
  }, [linkLayout]);
  // The routed links a pass had no time for find their way a few each
  // frame, and are drawn as they do, until none waits. Not while a drag
  // holds the page: its drop asks again.
  useEffect(() => {
    if (far || dragging || laidOut.current?.frozen !== false || routeCache.current.waiting.length === 0) return;
    const frame = requestAnimationFrame(() => {
      const pass = laidOut.current;
      if (!pass || pass.frozen) return;
      const began = performance.now();
      const next = nextRoutes(pass, routeCache.current, () => performance.now() - began < ROUTE_MS_A_FRAME);
      if (next === pass) return;
      laidOut.current = next;
      setSettle((n) => n + 1);
    });
    return () => cancelAnimationFrame(frame);
  }, [linkLayout, dragging, far]);
  // Parallel links folded into one line, where the page asks for it: worked
  // out from the page's shape, not from a drag, and drawn along the middle
  // member's own route, so folding and opening move no end.
  const foldOn = pg.canvas.foldParallel === true;
  const openFolds = useFoldView((s) => s.open);
  const viewOnly = useStore((s) => s.viewOnly);
  const presenting = useStore((s) => s.presenting);
  const diagnosis = useStore((s) => (foldOn ? s.diagnosis : null));
  // While a traced path is lit, every link it does not cross steps back.
  const pathLit = useStore((s) => s.highlightOwner === 'path');
  const pathLinks = useStore((s) => s.canvasPath);
  const allFolds = useMemo(() => {
    if (!foldOn || far) return NO_FOLDS;
    const opening = foldOpening(pg, diagnosis?.report);
    for (const e of structure.view.edges) if (e.selected) opening.add(e.id);
    const edges = structure.view.edges.filter((e) => structure.drawn.has(e.source) && structure.drawn.has(e.target));
    return foldsOf(edges, new Map(structure.view.nodes.map((n) => [n.id, n])), undefined, opening);
  }, [foldOn, far, structure.view, structure.drawn, diagnosis, pg]);
  // Those opened by hand are drawn link by link; the middle one of each
  // offers to fold them again.
  const { folds, foldOfMiddle } = useMemo(() => {
    const shut = allFolds.filter((f) => !openFolds.has(f.id));
    const middles = new Map(allFolds.filter((f) => openFolds.has(f.id)).map((f) => [f.middle, f.id]));
    return { folds: shut.length ? shut : NO_FOLDS, foldOfMiddle: middles };
  }, [allFolds, openFolds]);
  const foldsRef = useRef(folds);
  foldsRef.current = folds;
  const shownLayout = useMemo(() => {
    if (folds.length === 0) return linkLayout;
    const out = new Map<string, LinkLayout>(linkLayout);
    for (const f of folds) {
      const lay = linkLayout.get(f.middle);
      if (lay) out.set(f.id, lay);
    }
    return out;
  }, [linkLayout, folds]);
  const publishedLayout = useRef<typeof linkLayout | null>(null);
  if (publishedLayout.current !== shownLayout) {
    publishedLayout.current = shownLayout;
    setLinkLayout(shownLayout);
  }
  // Two links' labels that would be written on one another are each given a
  // line of space, by the rule the export uses. After the layout is
  // published, which is when an entry that did not change is the object it
  // was: a label is worked out again only for a link whose layout or data
  // changed, so moving a device costs its own links' labels and no others.
  const spotCache = useRef<SpotCache>(new WeakMap());
  const lineCache = useRef<LineCache>(new WeakMap());
  const settled = useRef<{
    spots: readonly LabelSpot[];
    nodes: readonly TopoNode[];
    nodeById: Map<string, TopoNode>;
    layout: ReadonlyMap<string, LinkLayout>;
    byId: Map<string, LabelSpot>;
    shifts: Map<string, LabelShift>;
  } | null>(null);
  const labelShifts = useMemo(() => {
    if (far) return settled.current?.shifts ?? NO_SHIFTS;
    let byId: Map<string, TopoNode> | null = null;
    const shapeOf = canvasShapeOf(nodeStyle);
    // The links drawn: a folded line's members are not.
    const hidden = folds.length ? new Set(folds.flatMap((f) => f.members)) : null;
    const edges = hidden ? view.edges.filter((e) => !hidden.has(e.id)) : view.edges;
    const spots = labelSpots(
      edges,
      linkLayout,
      (nodeId, lay) => {
        byId ??= new Map(view.nodes.map((n) => [n.id, n]));
        const n = byId.get(nodeId);
        // The name hangs under a glyph; a box has its name inside it.
        return n && shapeOf(n).round ? lay.sBottom + nameBlockHeight(n.data as DeviceNodeData) : null;
      },
      spotCache.current,
    );
    // The same labels in the same places, among the same devices: the same
    // answer, not worked out again (a selection, a status, a hover all come
    // through here).
    const was = settled.current;
    if (was && was.nodes === view.nodes && was.spots.length === spots.length && was.spots.every((s, i) => s === spots[i])) return was.shifts;
    const nodeById = new Map(view.nodes.map((n) => [n.id, n]));
    // Where the page changed since the labels were last placed: the devices
    // that moved, the links laid out again, piece by piece of their lines
    // as they were and as they are, and the labels that changed, each with
    // the reach a change is felt over. Only there is anything worked out
    // again; a drag frame costs the labels near what it moves, however far
    // across the page the links it moves run.
    let region: Rect[] | undefined;
    if (was) {
      const parts: Rect[] = [];
      const add = (l: number, t: number, r: number, b: number) => parts.push({ l: l - REACH, t: t - REACH, r: r + REACH, b: b + REACH });
      for (const n of view.nodes) {
        const before = was.nodeById.get(n.id);
        if (before === n) continue;
        // A drag hands in copies of the devices it does not move: what
        // counts is where each is and how big, and its name.
        const now = shapeOf(n);
        const then = before ? shapeOf(before) : null;
        if (then && then.x === now.x && then.y === now.y && then.w === now.w && then.h === now.h && before!.data === n.data) continue;
        for (const b of then ? [then, now] : [now]) add(b.x, b.y, b.x + b.w, b.y + b.h + 80);
      }
      let edgeById: Map<string, TopoEdge> | null = null;
      const pieces = (pts: ArrayLike<number>) => {
        for (let i = 0; i + 3 < pts.length; i += 2) add(Math.min(pts[i]!, pts[i + 2]!), Math.min(pts[i + 1]!, pts[i + 3]!), Math.max(pts[i]!, pts[i + 2]!), Math.max(pts[i + 1]!, pts[i + 3]!));
      };
      for (const [id, lay] of shownLayout) {
        const before = was.layout.get(id);
        if (before === lay) continue;
        edgeById ??= new Map(view.edges.map((e) => [e.id, e]));
        const e = edgeById.get(id);
        // The line as it was drawn, where that is still known; the box
        // round its two ends where it is not.
        const old = before ? lineCache.current.get(before) : undefined;
        if (old) pieces(old.pts);
        else if (before) add(Math.min(before.s.x, before.t.x), Math.min(before.s.y, before.t.y), Math.max(before.s.x, before.t.x), Math.max(before.s.y, before.t.y));
        if (e) pieces(lineOf(e, lay, lineCache.current).pts);
        else add(Math.min(lay.s.x, lay.t.x), Math.min(lay.s.y, lay.t.y), Math.max(lay.s.x, lay.t.x), Math.max(lay.s.y, lay.t.y));
      }
      for (const sp of spots) if (was.byId.get(sp.id) !== sp) add(sp.x - sp.w / 2, sp.y - sp.h / 2, sp.x + sp.w / 2, sp.y + sp.h / 2);
      region = parts;
    }
    // The scene is asked for only near the labels being placed.
    const scene = spots.some((sp) => sp.movable)
      ? (near: (r: Rect) => boolean) => sceneOf(view.nodes, edges, shownLayout, shapeOf as never, (n) => nameBlockHeight(n.data as DeviceNodeData), lineCache.current, near)
      : undefined;
    // Labels of links that did not change keep their places: a drag moves the
    // labels of the links it moves.
    const shifts = placeLabels(spots, scene, was ? { spots: was.byId, shifts: was.shifts, region } : undefined);
    settled.current = { spots, nodes: view.nodes, nodeById, layout: shownLayout, byId: new Map(spots.map((sp) => [sp.id, sp])), shifts };
    return shifts;
  }, [linkLayout, shownLayout, folds, view.nodes, view.edges, nodeStyle, far]);
  const publishedShifts = useRef<typeof labelShifts | null>(null);
  if (publishedShifts.current !== labelShifts) {
    publishedShifts.current = labelShifts;
    setLabelShifts(labelShifts);
  }
  useLayoutEffect(() => notifyLinkLayout(), [shownLayout, labelShifts]);
  // And port chips keep off them where they are now.
  useLayoutEffect(() => {
    if (!far) setChipLabels(labelObstacles(settled.current?.spots ?? [], labelShifts));
  }, [labelShifts, far]);

  // Port chips keep off the devices and the names hanging under them: their
  // boxes, from the page's shape, so a drag frame does not work them out
  // again. A name is as wide as its text at the canvas's 12 px, up to the
  // 190 px it wraps at.
  const structureNodes = structure.view.nodes;
  const portK = useSyncExternalStore(subscribePortScale, portScale);
  const blueprint = useStore((s) => s.settings.canvasTheme === BLUEPRINT_THEME);
  // While checks run a device may say how it answers under its name.
  const checking = useStore((s) => s.session.state !== 'stopped' && s.session.state !== 'error');
  const checks = useStore((s) => (checking ? s.doc.probes : null));
  useLayoutEffect(() => {
    // No chips are drawn far out.
    if (far) return;
    const shapeOf = canvasShapeOf(nodeStyle);
    const shapes = structureNodes.map((n) => ({ n, b: shapeOf(n), d: n.data as DeviceNodeData }));
    // And the names that grow with the port labels as the view goes out:
    // whole where there is the room, otherwise on one line of what there is.
    const nameK = nameScale(portK);
    const growing = nameRooms(
      shapes.filter(({ b, d }) => b.round && !d.labelStyle?.size).map(({ n, b, d }) => ({ id: n.id, x: b.x, y: b.y, w: b.w, h: b.h, label: d.label ?? '' })),
      nameK,
      blueprint ? { wrap: BLUEPRINT_NAME_WRAP } : {},
    );
    setNameRooms(growing, nameK);
    const checked = checks ? checkedIds(checks) : null;
    const boxes = chipObstacles(
      shapes.map(({ n, b, d }) => ({
        ...b,
        zone: n.type === 'device' && d.deviceType === 'zone',
        ...(b.round ? { nameH: nameBlockHeight(d), nameK: growing.has(n.id) ? nameK : 1, label: d.label ?? '', statusH: statusRoom(d), status: checked?.has(n.id) ?? false } : {}),
      })),
    );
    setChipObstacles(boxes);
    // What stands in an area is what its caption keeps off in the theme that
    // writes it large.
    setAreaCaptions(new Map(
      blueprint ? shapes.filter(({ n, d }) => n.type === 'device' && d.deviceType === 'zone').map(({ n, b, d }) => [n.id, captionPlace(b, boundaryTitle(d), boxes)] as const) : [],
    ));
  }, [structureNodes, nodeStyle, far, portK, blueprint, checks]);

  const { shown, drawn, lit, hiding, collapsed, folder, names } = structure;
  // The devices drawn: out of a drag, the canvas's; in one, the same
  // devices where the drag has them.
  const shownNodes = useMemo(
    () => (dragShown ? view.nodes.filter((n) => drawn.has(n.id)) : shown),
    [dragShown, view.nodes, drawn, shown],
  );

  // What each node was turned into last time, keyed on the node itself.
  // A new object for every node on every change told React Flow that all of
  // them had changed, so every device re-rendered on every frame of a drag of
  // one of them. An unchanged node now keeps its object.
  const derived = useRef(new WeakMap<TopoNode, { zIndex: number; locked: boolean; dimmed: boolean; holding: number; fill: string | undefined; out: TopoNode }>());
  // The stacking follows what each object is and its place in the list,
  // which a drag changes for none of them.
  const levels = useMemo(() => (far ? NO_LEVELS : stackLevels(shown)), [shown, far]);
  // The fill each device stands on, when it stands on a filled shape.
  const fills = useMemo(() => (far ? NO_FILLS : backdropFills(shownNodes)), [shownNodes, far]);
  const nodes = useMemo(
    () => {
      // Drawn far, React Flow is handed none of them.
      if (far) return NO_NODES;
      // The same for every device: read once, not once for each.
      const layerList = layersOf(layers);
      const folded = new Set(collapsed);
      return shownNodes.map((n, i) => {
        const locked =
          Boolean((n.data as { locked?: boolean }).locked) ||
          !isEditable((n.data as { layers?: string[] }).layers, layerList);
        // A section is a backdrop: it has to sit under the devices standing
        // in it, or it covers them and the diagram is a set of empty boxes.
        //
        // Everything else takes its stacking from its position in the
        // document's own node array rather than a flat 1 for
        // every node. React Flow keeps its own node lookup as a Map keyed
        // by id and updates entries in place — re-ordering the array we
        // pass it does not move anything in that Map's iteration order, so
        // "Bring forward"/"Send backward" (which only ever reordered the
        // array) were changing nothing anyone could see. An explicit,
        // array-position-derived zIndex is what actually drives paint
        // order, and it does respond to that reorder. The shapes at the very
        // back go under the links as well; `stackLevels` says which.
        const zIndex = levels.nodes[i] ?? i + 1;
        // Nothing on the page is dimmed while hiding: what would have been
        // faint is simply not here.
        const dimmed = !hiding && lit !== null && !lit.has(n.id);
        const holding = folded.has(n.id) ? folder(n.id).size : 0;
        const was = derived.current.get(n);
        const fill = fills.get(n.id);
        if (was && was.zIndex === zIndex && was.locked === locked && was.dimmed === dimmed && was.holding === holding && was.fill === fill) return was.out;
        // What a screen reader says for it.
        const ariaLabel = nodeAriaLabel(n, (t) => DEVICE_LABEL[t as DeviceType] ?? t);
        // On a filled shape the label takes ink that reads on that fill.
        const ink = labelInkOn(fill);
        const inked = ink
          ? { ...n, style: { ...n.style, '--label-ink': ink.ink, '--label-muted': ink.muted, '--label-halo': ink.halo } as TopoNode['style'] }
          : n;
        // Its size and handles, said up front: a large page is drawn only
        // where it is in sight, and what is out of sight is never measured.
        const known = sizeHints(n, n.type === 'device' && (n.data as { deviceType?: string }).deviceType !== 'text');
        const base = locked ? { ...inked, draggable: false, zIndex, ariaLabel, ...known } : { ...inked, zIndex, ariaLabel, ...known };
        // A collapsed device is marked, or a folded branch is
        // indistinguishable from a device that was never connected to
        // anything. How many it holds is in the menu item and the status
        // line, where there is room to say it in words.
        const classes = [n.className, dimmed ? 'is-dimmed' : '', holding > 0 ? 'is-collapsed' : '']
          .filter(Boolean)
          .join(' ');
        const out = dimmed || holding > 0 ? { ...base, className: classes } : base;
        derived.current.set(n, { zIndex, locked, dimmed, holding, fill, out });
        return out;
      });
    },
    [shownNodes, levels, fills, layers, lit, hiding, collapsed, folder, far],
  );
  // Names each link for a screen reader; Dims some. The copy is
  // kept per link object and reused while its label and dimming are unchanged,
  // and the list is made again only when the links or what is drawn change,
  // so a drag hands React Flow the same links on every frame.
  const derivedEdges = useRef(new WeakMap<TopoEdge, { ariaLabel: string; dimmed: boolean; zIndex: number; out: TopoEdge }>());
  const foldLines = useRef(new Map<string, { key: string; middle: TopoEdge; out: TopoEdge }>());
  // Over the shapes at the back of the stack, under everything else.
  const linkLevel = levels.links;
  // Where the links stand in the stack, for the layer of their labels.
  const flowStyle = useMemo(() => ({ '--links-level': linkLevel }) as CSSProperties, [linkLevel]);
  const edgesNow = useMemo(() => {
    if (far) return NO_EDGES;
    const unnamed = t('canvas.linkEndDevice');
    const nameOf = (id: string) => names.get(id) ?? unnamed;
    // A link with an end that is not drawn has nowhere to land.
    const edges = view.edges.filter((e) => drawn.has(e.source) && drawn.has(e.target));
    // Folded into one line, a path's link is crossed by the whole line.
    const crossed = new Set(pathLinks?.keys());
    for (const f of folds) if (f.members.some((m) => crossed.has(m))) crossed.add(f.middle);
    const shown = edges.map((e) => {
      const ariaLabel = edgeAriaLabel(e, nameOf);
      const dimmed = (!hiding && lit !== null && !(lit.has(e.source) && lit.has(e.target))) || (pathLit && !crossed.has(e.id));
      const was = derivedEdges.current.get(e);
      const zIndex = linkLevel;
      if (was && was.ariaLabel === ariaLabel && was.dimmed === dimmed && was.zIndex === zIndex) return was.out;
      // React Flow is given no handle names: a device has the one handle it
      // needs to draw a link at all, and a link named for a side the device
      // has no handle on would not be drawn. Where an end meets its device
      // is the layout's, which reads the page's own links, sides and all.
      const plain = { ...e, sourceHandle: null, targetHandle: null, ariaLabel, zIndex };
      // Its labels are drawn apart from its line, and fade with it by the
      // same word ("dimmed" in what the link is handed).
      const out = dimmed ? { ...plain, className: `${e.className ?? ''} is-dimmed`.trim(), data: { ...(e.data ?? {}), dimmed } } as unknown as TopoEdge : plain;
      derivedEdges.current.set(e, { ariaLabel, dimmed, zIndex, out });
      return out;
    });
    if (folds.length === 0 && foldOfMiddle.size === 0) return shown;
    // Each fold's members give way to one line, made again only when what
    // it is made of changes.
    const byId = new Map(shown.map((e) => [e.id, e]));
    const hidden = new Set<string>();
    const lines: TopoEdge[] = [];
    for (const f of folds) {
      const middle = byId.get(f.middle);
      if (!middle) continue;
      for (const m of f.members) hidden.add(m);
      const key = `${f.members.join(',')}|${nameOf(f.a)}|${nameOf(f.b)}`;
      const was = foldLines.current.get(f.id);
      if (was && was.key === key && was.middle === middle) {
        lines.push(was.out);
        continue;
      }
      const d = (middle.data ?? {}) as Record<string, unknown>;
      const out = {
        ...middle,
        id: f.id,
        selected: false,
        className: `${middle.className ?? ''} is-fold`.trim(),
        ariaLabel: t('link.fold.aria', { count: f.members.length, a: nameOf(f.a), b: nameOf(f.b) }),
        data: { ...d, label: '', sourcePortLabel: '', targetPortLabel: '', waypoints: undefined, fold: { count: f.members.length, members: f.members } },
      } as unknown as TopoEdge;
      foldLines.current.set(f.id, { key, middle, out });
      lines.push(out);
    }
    return [
      ...shown.filter((e) => !hidden.has(e.id)).map((e) => {
        // The middle of a group opened by hand offers to fold it again.
        const g = foldOfMiddle.get(e.id);
        return g ? { ...e, data: { ...(e.data ?? {}), foldOpen: g } } as TopoEdge : e;
      }),
      ...lines,
    ];
  }, [view.edges, names, drawn, lit, hiding, linkLevel, folds, foldOfMiddle, far, pathLit, pathLinks]);
  // The one list while every link in it is the link it was: a name typed
  // makes the list again and changes, at most, the links of one device.
  // React Flow reads the whole of a new list into its own store, every
  // link's ends looked up again, whether or not any of them changed.
  const shownEdges = useSteady(edgesNow, sameItems);
  // A large page is drawn only where it is in sight, never for paper. Its
  // links that run far from their two devices are looked after apart
  // (StrayLinks): found when the page or its layout changes, and not on a
  // frame of a drag, which moves a device that is in sight; the drop is
  // looked at as any other change is.
  const inSight = !printing && nodes.length >= CULL_MIN_NODES;
  const straysNow = useMemo(
    () => (!inSight ? NO_STRAYS : dragging ? null : linksLeavingTheirEnds(nodes, shownEdges, shownLayout)),
    [inSight, dragging, nodes, shownEdges, shownLayout],
  );
  const strays = useRef<readonly StrayLink[]>(NO_STRAYS);
  if (straysNow !== null) strays.current = straysNow;

  // In WebKit a pan slides the pane instead of painting the drawing again
  // (lib/panSlide.ts). Not a page drawn far, whose picture is a canvas of
  // its own, nor one that keeps elements only for what is in sight.
  const slides = !far && !inSight && !printing;
  useEffect(() => {
    if (!slides || document.documentElement.dataset.engine !== 'webkit') return;
    return slidePans(flowStore);
  }, [slides, flowStore]);

  // What React Flow is handed: nothing of a page drawn far; while the
  // elements take it back, what has been handed over so far and the links
  // between those; otherwise the page.
  const flowNodes = useMemo(() => (far ? NO_NODES : handed ? nodes.filter((n) => handed.has(n.id)) : nodes), [far, handed, nodes]);
  const flowEdges = useMemo(
    () => (far ? NO_EDGES : handed ? shownEdges.filter((e) => handed.has(e.source) && handed.has(e.target)) : shownEdges),
    [far, handed, shownEdges],
  );
  // One step of the handover a frame, each taking as many devices as the
  // frame before left time for; none while the view is being moved by hand,
  // whose frames are the hand's.
  const shownRef = useRef(shownNodes);
  useLayoutEffect(() => {
    shownRef.current = shownNodes;
  }, [shownNodes]);
  const pace = useRef({ last: 0, batch: HANDOVER_FIRST });
  useEffect(() => {
    if (!handed) return;
    if (handed === NONE_YET) pace.current = { last: 0, batch: HANDOVER_FIRST };
    let frame = 0;
    const step = (at: number) => {
      const s = flowStore.getState();
      if (s.domNode?.hasAttribute('data-moving')) {
        pace.current.last = 0;
        frame = requestAnimationFrame(step);
        return;
      }
      const [x, y, zoom] = s.transform;
      const missing = nearestInWindow(shownRef.current, { x, y, zoom }, s.width, s.height, 40).filter((id) => !handed.has(id));
      if (missing.length === 0) {
        setHanded(null);
        return;
      }
      const p = pace.current;
      if (p.last > 0) {
        const took = at - p.last;
        if (took > 40) p.batch = Math.max(4, Math.floor(p.batch / 2));
        else if (took < 24) p.batch = Math.min(HANDOVER_MOST, Math.ceil(p.batch * 1.5));
      }
      p.last = at;
      const next = new Set(handed);
      for (const id of missing.slice(0, p.batch)) next.add(id);
      setHanded(next);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [handed, flowStore]);

  /** Sends a batch of node changes where it belongs: positions still
   *  in flight to the drag overlay, everything else — and a drag's last
   *  position — to the document. */
  const route = useCallback(
    (changes: NodeChange<TopoNode>[]) => {
      const inFlight = (c: NodeChange<TopoNode>) => c.type === 'position' && c.dragging === true;
      const flying = changes.filter(inFlight);
      const rest = changes.filter((c) => !inFlight(c));
      const page = activePage(useStore.getState().doc);
      if (flying.length > 0) {
        // A drag is one undo step, taken as it starts — before anything
        // has moved — so one Ctrl+Z puts back everything it carried. A click
        // that moves nothing sends no position and takes no step.
        if (!dragNodesRef.current) useStore.getState().commit();
        // With what each device holds folded away, seen or not.
        let next = moveNodes(flying, dragNodesRef.current ?? page.nodes, foldsNow(useStore.getState()), page.canvas.layers);
        if (rest.length > 0) {
          next = applyNodeChanges(rest, next) as TopoNode[];
          useStore.getState().onNodesChange(rest);
        }
        dragNodesRef.current = next;
        const at = lookedAt.current;
        const shownNow = pageViewNodes(next, { layers: at.layers }, at.folded, at.printing);
        setDragShown(shownNow);
        const moved = new Map<string, TopoNode>();
        for (const n of next) if (pageNodeById(page, n.id)?.position !== n.position) moved.set(n.id, n);
        // A folded box goes where what it holds is carried (a section dragged
        // round it, say), and its chip goes with it.
        if (at.boxes.size > 0) {
          for (const n of shownNow) {
            if (!isCollapsed(n.id)) continue;
            const was = at.boxes.get(n.id);
            if (!was || was.x !== n.position.x || was.y !== n.position.y) moved.set(n.id, n);
          }
        }
        useDragOverlay.getState().publish(moved);
        return;
      }
      if (dragNodesRef.current) {
        dragNodesRef.current = null;
        setDragShown(null);
        useDragOverlay.getState().publish(null);
      }
      useStore.getState().onNodesChange(changes);
    },
    [],
  );

  /** A drag that ended without its last position arriving still lands where
   *  it was dropped. */
  const flushDrag = useCallback(() => {
    const flying = dragNodesRef.current;
    if (!flying) return;
    const page = activePage(useStore.getState().doc);
    const finals = flying
      .filter((n) => pageNodeById(page, n.id)?.position !== n.position)
      .map((n) => ({ type: 'position', id: n.id, position: n.position, dragging: false }) as NodeChange<TopoNode>);
    route(finals);
  }, [route]);

  /** Lines a dragged device up with the ones already placed, as the move
   *  arrives rather than after it.
   *
   *  Correcting the position from `onNodeDrag` does not hold: React Flow is
   *  mid-drag and its next event overwrites whatever was written, so the
   *  guide appeared and the device landed a few pixels out anyway. Rewriting
   *  the change on its way through is the only point at which the corrected
   *  position is the one React Flow goes on to use.
   *
   *  Grid snapping is not a substitute. It quantises to ten pixels, which is
   *  not the same as being in line — two devices can both sit on the grid and
   *  still be four pixels out from each other, and four pixels out is what a
   *  diagram looks untidy for. */
  const onNodesChange = useCallback(
    (all: NodeChange<TopoNode>[]) => {
      // A selection begun anew replaces the one there was. React Flow lets
      // go of what it holds; what is folded away behind a chip it does not.
      const flow = flowStore.getState();
      if (all.some((c) => c.type === 'select') && (!flow.multiSelectionActive || flow.userSelectionRect)) useStore.getState().dropFolded();
      // A folded group's box is drawn, not kept: it is made again whenever
      // what it holds moves, and React Flow measures each new one. Its size
      // describes nothing in the document, and handed on, each measure
      // rewrote the page (which made the box again) and ended a drag under
      // way. Selected or moved, it is what it holds that is.
      const folds = foldsNow(useStore.getState());
      const changes: NodeChange<TopoNode>[] = [];
      for (const c of all) {
        if (c.type === 'add' || !isCollapsed(c.id)) {
          changes.push(c);
          continue;
        }
        const inside = folds.behind.get(c.id) ?? [];
        // Less what a filter hides of it; let go, with its links, which
        // are not drawn and would stay marked.
        if (c.type === 'select' && c.selected) {
          for (const id of inside) if (lookedAt.current.reach.has(id)) changes.push({ type: 'select', id, selected: true });
        } else if (c.type === 'select') useStore.getState().unselectFolded(c.id);
        const from = lookedAt.current.boxes.get(c.id);
        if (c.type !== 'position' || !c.position || !from) continue;
        const on = activePage(useStore.getState().doc);
        const layerList = layersOf(on.canvas.layers);
        for (const id of inside) {
          const n = pageNodeById(on, id);
          if (!n || (n.data as { locked?: boolean }).locked || !isEditable((n.data as { layers?: string[] }).layers, layerList)) continue;
          changes.push({ type: 'position', id, position: { x: n.position.x + c.position.x - from.x, y: n.position.y + c.position.y - from.y }, dragging: c.dragging });
        }
      }
      if (changes.length === 0) return;
      const showGuides = useDragOverlay.getState().showGuides;
      // Defaulted on. A document saved before this existed has no value here,
      // and reading that as "off" quietly disabled guides for every diagram
      // already drawn.
      // Grid snap is the project's setting, inverted while Alt is held;
      // Alt also refuses the guides for that drag.
      const gridOn = Boolean(useStore.getState().doc.gridSnap) !== altDown.current;
      // Read when the change arrives, not from the render that made this
      // handler, so that React Flow is handed the same one on every draw.
      const page = activePage(useStore.getState().doc);
      // The grid that is drawn is the grid things land on.
      const step = snapStep(rf.getZoom());
      const toGrid = (v: number) => Math.round(v / step) * step;
      if (!(page.canvas.snapEnabled ?? true) || altDown.current) {
        if (altDown.current) showGuides([]);
        const single = changes.filter((c) => c.type === 'position' && c.position);
        if (gridOn && single.length === 1) {
          route(
            changes.map((c) =>
              c === single[0] && c.type === 'position' && c.position
                ? { ...c, position: { x: toGrid(c.position.x), y: toGrid(c.position.y) } }
                : c,
            ),
          );
          return;
        }
        route(changes);
        return;
      }
      // Includes the last change of a drag, which arrives with `dragging`
      // already false and carries React Flow's own final position. Skipping
      // it let the guide show all the way through and then put the device
      // back where the pointer was, a few pixels out.
      const dragging = changes.filter(
        (c): c is NodeChange<TopoNode> & { id: string; position: { x: number; y: number } } =>
          c.type === 'position' && Boolean(c.position),
      );
      if (dragging.length !== 1) {
        // Nothing to line up against for a multi-selection drag: the whole
        // group is moving and its members are already in line with each other.
        if (dragging.length === 0 && changes.some((c) => c.type === 'position')) showGuides([]);
        route(changes);
        return;
      }

      const moving = dragging[0]!;
      const node = (dragNodesRef.current ?? page.nodes).find((n) => n.id === moving.id);
      if (!node) {
        route(changes);
        return;
      }
      // In diagram units. Ten screen pixels at quarter zoom is forty units,
      // and a snap that grabs from forty away feels like the device is being
      // taken out of your hands.
      const tolerance = 7 / Math.max(0.2, rf.getZoom());
      // Lined up with what is drawn, not with what is folded away.
      const others = (dragNodesRef.current ?? page.nodes).filter((n) => n.id !== moving.id && !n.selected && !folds.holderOf.has(n.id)).map(boxOf);
      const dragged = { ...boxOf(node), ...moving.position };
      const found = alignmentFor(dragged, others, tolerance);

      // Lining up is half of tidy; the other half is the gaps being equal.
      // Where both an edge and a rhythm are within reach on the same axis,
      // the one asking for the smaller correction wins: whichever the device
      // was already closer to is the one the person was aiming at.
      const settledAt = { x: found.x, y: found.y };
      const spacingGuides: Guide[] = [];
      const span = (from: number[], to: number[]) => ({
        from: Math.min(...from),
        to: Math.max(...to),
      });

      // "Nothing to snap to" is not a competitor: when no edge lined up,
      // found.x is just where the box already is, and comparing against that
      // zero made the rhythm unreachable except when an accidental edge
      // alignment happened to coexist.
      const xAligned = found.guides.some((g) => g.orientation === 'vertical');
      const rhythmX = spacingHint(dragged, others, 'x', tolerance);
      if (
        rhythmX !== null &&
        (!xAligned || Math.abs(rhythmX - dragged.x) <= Math.abs(found.x - dragged.x))
      ) {
        settledAt.x = rhythmX;
        const edges = span(
          [rhythmX, ...others.map((o) => o.x)],
          [rhythmX + dragged.w, ...others.map((o) => o.x + o.w)],
        );
        spacingGuides.push({
          orientation: 'horizontal',
          at: settledAt.y + dragged.h / 2,
          ...edges,
        });
      }

      const yAligned = found.guides.some((g) => g.orientation === 'horizontal');
      const rhythmY = spacingHint(dragged, others, 'y', tolerance);
      if (
        rhythmY !== null &&
        (!yAligned || Math.abs(rhythmY - dragged.y) <= Math.abs(found.y - dragged.y))
      ) {
        settledAt.y = rhythmY;
        const edges = span(
          [rhythmY, ...others.map((o) => o.y)],
          [rhythmY + dragged.h, ...others.map((o) => o.y + o.h)],
        );
        spacingGuides.push({
          orientation: 'vertical',
          at: settledAt.x + dragged.w / 2,
          ...edges,
        });
      }

      // A guide for an edge the device is no longer snapped to would be a
      // line pointing at nothing.
      const keptGuides = found.guides.filter((g) =>
        g.orientation === 'vertical' ? settledAt.x === found.x : settledAt.y === found.y,
      );

      // Guides win; where neither an edge nor a rhythm took an axis,
      // the grid does, if it is on.
      if (gridOn) Object.assign(settledAt, snapUnguided(settledAt, keptGuides, spacingGuides, snapStep(rf.getZoom())));
      // Shown only while the device is held. The last change of a drag (and
      // the one React Flow sends when it abandons a drag, which calls no
      // drag-stop handler) still lands in line, but takes the guides away
      // rather than drawing them again for nothing to clear.
      showGuides(guidesLive.current && moving.type === 'position' && moving.dragging === true ? [...keptGuides, ...spacingGuides] : []);
      route(
        changes.map((c) =>
          c === moving ? { ...c, position: { x: settledAt.x, y: settledAt.y } } : c,
        ) as NodeChange<TopoNode>[],
      );
    },
    [rf, route, altDown, guidesLive, flowStore],
  );

  /** A selection of a folded line is a selection of the links it holds,
   *  which opens it; nothing else is asked of a fold. */
  const onEdgesChange = useCallback((changes: EdgeChange<TopoEdge>[]) => {
    // As for the devices: a link clicked alone is the selection.
    const flow = flowStore.getState();
    if (changes.some((c) => c.type === 'select') && (!flow.multiSelectionActive || flow.userSelectionRect)) useStore.getState().dropFolded();
    const out: EdgeChange<TopoEdge>[] = [];
    for (const c of changes) {
      if ('id' in c && isFoldId(c.id)) {
        const f = foldsRef.current.find((x) => x.id === c.id);
        if (f && c.type === 'select') for (const m of f.members) out.push({ ...c, id: m });
        continue;
      }
      out.push(c);
    }
    if (out.length) useStore.getState().onEdgesChange(out);
  }, [flowStore]);

  const onNodeDragStart = useCallback(() => {
    guidesLive.current = true;
    dragHeld.current = true;
  }, [guidesLive, dragHeld]);
  // A box of selected devices dragged as one is the same hold.
  const onSelectionDragStart = useCallback(() => {
    dragHeld.current = true;
  }, [dragHeld]);
  const onSelectionDragStop = useCallback(() => {
    dragHeld.current = false;
  }, [dragHeld]);
  const onNodeDragStop = useCallback(() => {
    guidesLive.current = false;
    dragHeld.current = false;
    useDragOverlay.getState().showGuides([]);
    // After React Flow's own last change for the drag, if it sent one.
    setTimeout(flushDrag, 0);
  }, [flushDrag, guidesLive, dragHeld]);

  return (
    <LinksInSightOnly.Provider value={inSight}>
    <ReactFlow
      nodes={flowNodes}
      edges={flowEdges}
      // Said on the element for the stylesheet: a page drawn far gives the
      // viewport no layer of its own while it is panned (styles.css).
      data-far={far ? '' : undefined}
      style={flowStyle}
      nodeTypes={nodeTypes}
      edgeTypes={edgeTypes}
      // A selected object keeps its place in the stack. Raised to the top
      // for as long as it was selected, it showed nothing when it was sent
      // backward or to the back — the very moment it is selected.
      elevateNodesOnSelect={false}
      onNodesChange={onNodesChange}
      onEdgesChange={onEdgesChange}
      onNodeDragStart={onNodeDragStart}
      onSelectionDragStart={onSelectionDragStart}
      onSelectionDragStop={onSelectionDragStop}
      onNodeDragStop={onNodeDragStop}
      /* A new link is drawn from a device's ring band (LinkBands), not from
         React Flow's handles. One stays on every device, hidden and not
         connectable, because React Flow draws no link to a device without
         one. Loose mode stays: in strict mode a link's end is looked for
         only among target handles, and every handle is a source. */
      connectionMode={ConnectionMode.Loose}
      /* A large page keeps elements only for what the window shows
         (lib/flowCull.ts). */
      onlyRenderVisibleElements={inSight}
      minZoom={0.01}
      maxZoom={100}
      onNodeClick={onNodeClick}
      onEdgeClick={onEdgeClick}
      onEdgeDoubleClick={onEdgeDoubleClick}
      onPaneClick={onPaneClick}
      onNodeContextMenu={onNodeContextMenu}
      onEdgeContextMenu={onEdgeContextMenu}
      onSelectionContextMenu={onSelectionContextMenu}
      onPaneContextMenu={onPaneContextMenu}
      onMoveStart={onMoveStart}
      onMove={onMove}
      onMoveEnd={onMoveEnd}
      /* No grid snap. It quantises to ten pixels, which is not the same as
         being in line — two devices can both sit on the grid and still be
         four pixels out from each other — and it fights the alignment
         guides for the last few pixels of every drag. Lining up with the
         neighbours is what people are actually trying to do. */
      /* The way Lucidchart and Visio work, because that is what anyone
         opening this already knows.

         Left-drag on empty canvas draws a selection box and the devices it
         catches move together. Holding space turns the pointer into a hand
         and drags the whole diagram — as does the middle button, which is
         the other thing people reach for. Shift-drag still adds to a
         selection, and Ctrl-click still picks devices one at a time. */
      /* React Flow's own arrow-key movement is off: it moved a focused node
         five pixels on top of our one-pixel nudge, so a single press walked
         a device six. Ours is the only keyboard movement. */
      disableKeyboardA11y
      /* Nor while presenting, where the page is shown and not worked on. */
      nodesDraggable={!viewOnly && !presenting}
      panOnDrag={PAN_BUTTONS}
      selectionOnDrag={!panning}
      selectionMode={SelectionMode.Partial}
      selectionKeyCode="Shift"
      /* Either key: on a Mac, Control+click is the system's secondary
         click and never reaches here as a click, and Command is the key
         a Mac adds to a selection with. */
      multiSelectionKeyCode={MULTI_SELECT_KEYS}
      /* The wheel zooms to the cursor, or scrolls like a document
         with Ctrl (or a pinch) zooming — the machine's choice. */
      zoomOnScroll={wheelMode === 'zoom'}
      panOnScroll={wheelMode === 'scroll'}
      zoomOnPinch
      /* A double click writes: text on empty canvas or on a link, a new name
         on a device's. Doubling the zoom as well took what was being
         written about off the screen. */
      zoomOnDoubleClick={false}
      deleteKeyCode={null}
      /* React Flow's credit stays, in the corner under the logo where it
         reads as a credit and not as part of the diagram. Its link opens
         in the system's browser (openAttribution); the stylesheet keeps
         it clear of the rulers and the overlays and off paper. */
      attributionPosition="top-left"
      onClickCapture={openAttribution}
      onAuxClickCapture={openAttribution}
      defaultEdgeOptions={DEFAULT_EDGE_OPTIONS}
    >
      {children}
      {(far || handed) && (
        <FarView
          nodes={shownNodes}
          edges={structure.view.edges}
          lit={hiding ? null : lit}
          reach={reach}
          live={far && !opening}
          elements={handed}
          blank={opening}
          onNodesChange={onNodesChange}
          onDragStart={onNodeDragStart}
          onDragStop={onNodeDragStop}
        />
      )}
      {strays.current.length > 0 && (
        <StrayLinks strays={strays.current} onClick={onEdgeClick} onDoubleClick={onEdgeDoubleClick} onContextMenu={onEdgeContextMenu} />
      )}
      <LinkBands nodeStyle={nodeStyle} lookOnly={presenting} />
    </ReactFlow>
    </LinksInSightOnly.Provider>
  );
});
