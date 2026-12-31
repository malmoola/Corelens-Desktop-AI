import { followPointer } from '../lib/pointerDrag';
import { nodeForDrop } from '../lib/paletteDrop';
import { diagramCover, focusMoves, spaceIs, type SpaceIs } from '../lib/handKey';
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  MiniMap,
  useReactFlow,
  useStoreApi,
  useStore as useFlowStore,
} from '@xyflow/react';
import '@xyflow/react/dist/style.css';

import { EdgeMarkerDefs, nearestFractionOnPath } from './edges/LiveEdge';
import { allPaths } from './edges/pathRegistry';
import { canvasPalette, type Ground } from '../theme';
import { ContextMenu, submenu, type MenuItem } from './ContextMenu';
import { FindBox } from './FindBox';
import { ColourLegend } from './ColourLegend';
import { FilterPill } from './FilterPill';
import { clearDrawnFromDevices, fillDrawnFromDevices } from './drawnLinksAction';
import { ShortcutHelp } from './ShortcutHelp';
import { GuidePanel } from './GuidePanel';
import { CommandPalette, type PaletteCommand } from './CommandPalette';
import { hidingUnmatched, litNodes } from '../lib/canvasFilter';
import { collapseLabel, foldedNodes, nodesInWords, worthCollapsing } from '../lib/collapseBranch';
import { AUTO_FOLD_ZOOM, SMALL_PAGE, autoFoldZoom, fanHolders, keepChips } from '../lib/clusters';
import { FAR_VIEW_MIN, boundsOf, deviceAt, devicesInBox, farAsked, farLines, fitFor } from '../lib/farView';
import { fitFoot, fitPadding, openingPadding, setFitFolds } from '../lib/fitRoom';
import { useFarView } from '../state/farView';
import { farHand } from './FarView';
import { CLOSE_ZOOM } from '../lib/linkCounts';
import { deviceContext, devicesContext, linkContext } from '../lib/aiChat';
import { devicesAmong, diagnoseNames } from '../lib/selectionActions';
import { isContainer, isDevice } from '../lib/deviceKind';
import { overviewColour } from '../lib/overview';
import { CanvasCrumbs, ClusterChips, type ChipSpec, type Crumb } from './ClusterChips';
import { nearestInDirection, nearestTo, type Direction } from '../lib/spatialNav';
import { InkStrokes, InkTools } from './InkLayer';
import { Page } from './Page';
import { PageTabs } from './PageTabs';
import { effectivePage } from '../lib/pageRect';
import { fitPageToContent } from './fitPageAction';
import { crumbLabel, groupIdOf, isCollapsed } from '../lib/collapse';
import { resetToDefault, styleOf } from '../lib/linkDefaults';
import { foldsNow, useStore, type TopoEdge, type TopoNode } from '../state/store';
import { drawnSheet, pageHealthKey } from '../state/chromeSelectors';
import { CanvasMiniMap, OVERVIEW, overviewScale, useOverviewSize, useWholePageInView } from './CanvasMiniMap';
import { drawnBoxes, openingView } from '../lib/openingView';
import { fittedInstead, showFit } from '../lib/fittedView';
import { usePageViews } from './usePageViews';
import { sameItems, sameMap, sameSet, useSteady } from '../lib/useSteady';
import { activePage, withPage } from '../lib/pages';
import { ManagedNote, useAdminPolicy } from './AdminPolicy';
import { drawnAsServer } from '../lib/windowsServer';
import { getDeviceInfo, openConsole, openSsh, openSshElsewhere, openSshMany, openServer, openTelnet, sshTheseLabel } from './sshActions';
import { jumpCandidates } from '../lib/sshLaunch';
import { isDesktop } from '../lib/ipc';
import { selectionLacksAddress, selectionTargets } from '../lib/backupTargets';
import { t } from '../i18n';
import { diagnoseArgs } from '../lib/diagnose';
import { advisoryDeviceOf, checkAdvisories } from './AdvisoryCheck';
import { openNeighbours } from './NeighboursDialog';
import { arrangeByLayerMessage } from './arrangeMessages';
import { arrangeSelection, viewToResult, viewWithStep } from './arrangeView';
import { leftTheView, shownPart } from '../lib/arrangeView';
import { uid } from '../lib/id';
import { DEVICE_LABEL } from './icons';
import { shapeDefaultFields } from '../lib/shapeCatalog';
import { frameAround, withBoxAtBack } from '../lib/groupBox';
import { useDragOverlay } from '../state/dragOverlay';
import { restack, sameOrder, type Restack } from '../lib/zOrder';
import { addPoint, insidePolygon, lassoed, linkLinesOf, linksAcrossBox, linksThrough, type LinkLine, type Point } from '../lib/lasso';
import { ManyLinksSelected } from './edges/manyLinks';
import { PRINT_ACTUAL_ZOOM } from '../lib/pageSize';
import { ART_VECTOR, artScaleStep, setArtScale } from '../lib/artBitmap';
import { Rulers } from './Rulers';
import { TraceMark } from './edges/traced';
import { LinkDots } from './edges/LinkDots';
import { DiagnosisOverlay } from './edges/DiagnosisOverlay';
import { isFoldId } from '../lib/bundles';
import { foldsFor, pathOverlay, findingMarks } from '../lib/diagnosisOverlay';
import { EdgeHitHost, EdgeHitLayer, type EdgeLayerHosts } from './edges/edgeHitLayer';
import { AlignmentGuides, CanvasFlow, type CanvasStructure } from './CanvasFlow';
import { openPage, pageView, pageViewNodes } from '../lib/pageView';
import { isLogicalLink } from '../lib/linkStyle';
import { hideLogicalLinks, logicalLinks } from './logicalLinksAction';
import { foldsOfView, keepFolds, withFolded, withinReach } from '../lib/folds';
import { BLUEPRINT_THEME, groundFor } from '../themes/blueprint-classic';
import { BlueprintTitleBlock } from '../themes/blueprint-classic/BlueprintPanels';
import { starScale } from '../lib/starMark';
import { portLabelScale } from '../lib/portLabels';
import { setPortScale } from './edges/portScale';
import { nameScale } from '../lib/nameRoom';
import type { DeviceNodeData, DeviceType, LinkData, NoteNodeData, HealthStatus } from '../types/domain';

/** Links caught by a box or a lasso, with a folded line standing for the
 *  links it holds. */
function withFoldMembers(ids: ReadonlySet<string>, drawn: readonly { id: string; data?: unknown }[]): Set<string> {
  const out = new Set<string>();
  for (const id of ids) {
    if (!isFoldId(id)) {
      out.add(id);
      continue;
    }
    const members = (drawn.find((e) => e.id === id)?.data as { fold?: { members: string[] } } | undefined)?.fold?.members ?? [];
    for (const m of members) out.add(m);
  }
  return out;
}

/** How big a shape arrives. A section is an area, so it arrives as one — a
 *  176x96 section would have to be resized before it could hold anything. */
function defaultSize(type: DeviceType): { width: number; height: number } {
  if (type === 'zone') return { width: 420, height: 300 };
  if (type === 'callout') return { width: 190, height: 64 };
  if (type === 'text') return { width: 168, height: 44 };
  // Shapes keep the card proportions; a device is its glyph, and a
  // glyph's bounds are square so the corners sit on the drawn shape.
  if (['rectangle', 'rounded', 'circle', 'diamond', 'cloud'].includes(type)) {
    return { width: 168, height: 92 };
  }
  return { width: 76, height: 76 };
}

/** No hop of a diagnosis is drawn on a fold's chip. */
const NO_CHIPS: ReadonlyMap<string, string> = new Map();

/** Below this zoom the canvas draws devices and links without their detail:
 *  at 0.4 a 12px label is under five pixels tall. */
export const FAR_ZOOM = 0.4;
/** How long the view stays still after it was moved by hand before the
 *  far and close classes follow the zoom. */
const ZOOM_SETTLE_MS = 150;
/** The grid a dragged object snaps to: the page's minor grid lines. */
export const GRID_STEP = 12;
/** …and only on a page this large — the same line culling was held
 *  to: below it, the canvas draws as it always has. */
export const FAR_MIN_DEVICES = 500;

export function makeDeviceNode(type: DeviceType, x: number, y: number): TopoNode {
  const data: DeviceNodeData = {
    label: DEVICE_LABEL[type],
    deviceType: type,
    tags: [],
    locked: false,
    maintenance: false,
    showDetails: true,
    // Ports, rack height and a management address to fill in.
    ...shapeDefaultFields(type, uid),
  };
  const { width, height } = defaultSize(type);
  return {
    id: uid(),
    type: 'device',
    position: { x, y },
    width,
    height,
    data,
  };
}

/**
 * The minimap, plain or coloured by health. Its own component so the
 * probe results it listens to re-render the minimap, not the whole canvas.
 * Health is carried by shape as well as colour: a down device is outlined
 * dashed, a warning one outlined solid.
 */
const HealthMiniMap = memo(function HealthMiniMap({ health, ground, nodes, large }: { health: boolean; ground: Ground; nodes: readonly TopoNode[]; large: boolean }) {
  // What a device's health is read from: the probe results, whether the
  // session is running, and the document (its probes, a device in
  // maintenance). They key the colouring below, so the minimap redraws its
  // devices when one of them changes, and not on every render of the
  // canvas around it.
  //
  // Read as each device's health in one string, which is a different one
  // exactly when a health is: keyed on the document, every device of the
  // minimap was drawn again for each click that selected one.
  const healthKey = useStore((s) => (health ? pageHealthKey(s) : null));
  const nodeColor = useCallback(
    (n: TopoNode) => {
      const status: HealthStatus = health ? useStore.getState().nodeStatus(n.id) : 'unknown';
      return overviewColour(n, status, ground);
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps -- nodeStatus reads these from the store
    [health, ground, healthKey],
  );
  const nodeClassName = useCallback(
    (n: TopoNode) => [isContainer(n) ? 'cv-mm-area' : '', health && n.type !== 'note' ? `cv-mm-${useStore.getState().nodeStatus(n.id)}` : ''].filter(Boolean).join(' '),
    // eslint-disable-next-line react-hooks/exhaustive-deps -- nodeStatus reads these from the store
    [health, healthKey],
  );
  // While the whole diagram is in view the overview says nothing the page
  // does not, so it fades back and returns on hover — or the moment
  // something is off the edge.
  // Read from the flow's own store as one yes-or-no, so a pan re-renders the
  // overview only when the answer changes — it used to re-render on every
  // step of one, measuring every device and the pane again each time.
  const quiet = useWholePageInView();
  // Sized for the pane it is over, here and on the stylesheet's side alike:
  // React Flow draws its picture at the size it is given, and a box made
  // smaller round it left the picture hanging out of it.
  const size = useOverviewSize();
  const rf = useReactFlow();
  // A click centres the view where it fell; a drag is React Flow's.
  const centreAt = useCallback((_: unknown, at: { x: number; y: number }) => {
    void rf.setCenter(at.x, at.y, { zoom: rf.getZoom() });
  }, [rf]);
  // A large page's overview is one canvas: an element per device was a
  // fifth of every frame at five thousand, and React Flow's own overview
  // draws nothing of a page drawn from far out.
  if (large) return <CanvasMiniMap nodes={nodes} health={health} ground={ground} quiet={quiet} />;
  return (
    <MiniMap<TopoNode>
      pannable
      zoomable
      className={`cv-minimap${health ? ' is-health' : ''}${quiet ? ' is-quiet' : ''}`}
      style={size}
      ariaLabel={t('canvas.overview.label')}
      onClick={centreAt}
      nodeColor={nodeColor}
      nodeClassName={nodeClassName}
      maskColor={canvasPalette(ground).minimapMask}
    />
  );
});

/**
 * What the zoom decides on its own: the far and close classes on the
 * canvas, and fans folding as the view goes out past the line.
 *
 * Kept apart from the canvas so that the zoom crossing one of those lines
 * renders this and nothing else; the canvas around it does not hear of it.
 */
const ZoomBands = memo(function ZoomBands({
  root,
  panning,
  foldFans,
  structure,
  large,
  shown,
  farOff,
  printing,
  presenting,
}: {
  root: React.RefObject<HTMLDivElement | null>;
  /** The canvas's own class list changes with this, and the bands are
   *  written back after it. */
  panning: boolean;
  foldFans: boolean;
  /** The page's shape: its devices and what links them. */
  structure: string;
  /** Whether the page is a large one, the objects of it that are drawn,
   *  and whether it may be drawn far at all: what the far view is asked of
   *  (see CanvasFlow, which asks the same). */
  large: boolean;
  shown: readonly TopoNode[];
  farOff: boolean;
  printing: boolean;
  presenting: boolean;
}) {
  // Zoomed far out over a large diagram, a device's name, status line
  // and badge, its connection handles and a link's hit band and labels are too
  // small to read or use — and they were most of what Chrome repainted on every
  // frame of a pan (at 5,000 devices, a pan took a third of the time with them
  // hidden). One class, which changes only when the answer does, hides them;
  // nothing re-renders. Only on a large page: an ordinary diagram fitted to the
  // window is often below 40% too, and has nothing to gain from losing them.
  // Counted in what the page draws, not in what React Flow holds: while the
  // elements take a page back from the far view it holds only some of them,
  // and the first to come back would be drawn with everything this hides.
  const crowded = shown.length >= FAR_MIN_DEVICES;
  const far = useFlowStore((s) => crowded && s.transform[2] < FAR_ZOOM);
  // Close up a device does not say how many links it has: they are in sight.
  const close = useFlowStore((s) => s.transform[2] > CLOSE_ZOOM);
  // Below its own size a line one unit wide is less than a pixel, and one
  // drawn without smoothing (Blueprint Classic's) is there or it is not.
  const reduced = useFlowStore((s) => !printing && s.transform[2] < 1);
  // Zoomed out past the line where labels go, every fan of six or more
  // folds into a chip on its own — unless the setting is off, or the fan
  // was opened from its chip, which is the one way back in.
  // A page a window shows whole folds later than a large one, and never at
  // the view that shows it (`autoFoldZoom`).
  const objects = useStore((s) => activePage(s.doc).nodes.length);
  const wholePage = useRef<{ nodes: readonly TopoNode[]; sheet: unknown; width: number; height: number; foot: number; line: number } | null>(null);
  const foldLine = (width: number, height: number): number => {
    const page = activePage(useStore.getState().doc);
    const was = wholePage.current;
    // What the title block takes of the foot, Fit leaves it: the view that
    // shows the page is that much further out.
    const foot = fitFoot();
    if (was && was.nodes === page.nodes && was.sheet === page.canvas.sheetRect && was.width === width && was.height === height && was.foot === foot) return was.line;
    let fitted: number | null = null;
    if (page.nodes.length <= SMALL_PAGE && width > 0 && height > 0) {
      const sheet = (page.canvas.sheet ?? true) ? effectivePage(page.canvas.sheetRect, page.nodes) : null;
      const b = sheet ? { x: sheet.x, y: sheet.y, width: sheet.w, height: sheet.h } : boundsOf(page.nodes);
      if (b) fitted = fitFor(b, width, height, fitPadding(sheet ? 0.08 : 0.2, height, !sheet)).zoom;
    }
    const line = autoFoldZoom(page.nodes.length, fitted);
    wholePage.current = { nodes: page.nodes, sheet: page.canvas.sheetRect, width, height, foot, line };
    return line;
  };
  const zoomedOut = useFlowStore((s) => s.transform[2] < (objects > SMALL_PAGE ? AUTO_FOLD_ZOOM : foldLine(s.width, s.height)));
  // How much a starred device's star is enlarged to stay in sight, in a
  // few steps; on paper it is drawn at its own size.
  const star = useFlowStore((s) => (printing ? 1 : starScale(s.transform[2])));
  // How much port labels grow to stay readable zoomed out; on paper, their
  // own size.
  const portK = useFlowStore((s) => (printing ? 1 : portLabelScale(s.transform[2])));
  // The size the devices' drawings are kept as pictures at; on paper, the
  // drawings themselves.
  const art = useFlowStore((s) => (printing ? ART_VECTOR : artScaleStep(s.transform[2], window.devicePixelRatio || 1)));

  // Whether the page asks to be drawn far (lib/farView.ts). The canvas
  // draws it far the moment it asks; here it is let go of again, with
  // everything else the zoom decides, once the view has come to rest.
  const farAllowed = large && !printing && !farOff;
  const wantFar = useFlowStore(
    (s) => farAllowed && farAsked(true, shown, { x: s.transform[0], y: s.transform[1], zoom: s.transform[2] }, s.width, s.height, useFarView.getState().held),
  );
  // The fans fold and open with the classes: where the zoom last came to
  // rest, not where a turn of the wheel happens to be passing.
  const [folding, setFolding] = useState(zoomedOut);
  // How often the view has come to rest on the other side of the line, or
  // back on this one: gone in and out again within one gesture, or before
  // the one that went in had settled, it comes to rest where it was, and is
  // no less zoomed out again.
  const [passes, setPasses] = useState(0);
  const passed = useRef(false);

  // Set on the element directly, after the canvas has written its own
  // classes; `panning` is here so that they are set again when it has.
  // A line crossed in the middle of a zoom or a pan restyled the whole
  // drawing in that frame, and again at every crossing back; while the view
  // is being moved by hand (`data-moving` on the flow, see CanvasFlow) the
  // classes wait, and follow once it stops,
  // so a gesture that crosses a line pays for it once, at its end. Anything
  // else (opening a page, a fit, a print) is drawn as it is asked for, at once.
  // The page let go of by the far view waits the same way, and for a glide
  // the program makes as well (`data-gliding`): the elements take the page
  // back where the view lands, not along the way. One wait for both, so
  // that fans opening and elements coming back are one piece of work.
  const flowStore = useStoreApi();
  const held = useFarView((s) => s.held);
  const applied = useRef<{ far: boolean; close: boolean; reduced: boolean; star: number; portK: number; art: number; out: boolean } | null>(null);
  useLayoutEffect(() => {
    const el = root.current;
    if (!el) return;
    const write = (v: { far: boolean; close: boolean; reduced: boolean; star: number; portK: number; art: number; out: boolean }) => {
      el.classList.toggle('is-far', v.far);
      el.classList.toggle('is-close', v.close);
      el.classList.toggle('is-reduced', v.reduced);
      el.style.setProperty('--cv-star-k', String(v.star));
      setPortScale(v.portK);
      el.style.setProperty('--cv-name-k', String(nameScale(v.portK)));
      setArtScale(v.art);
      setFolding(v.out);
      applied.current = v;
    };
    /** What the zoom is now, written once the view is at rest. */
    const rest = (v: Parameters<typeof write>[0]) => {
      write(v);
      if (!passed.current) return;
      passed.current = false;
      setPasses((n) => n + 1);
    };
    const flow = flowStore.getState().domNode;
    const moving = () => flow?.hasAttribute('data-moving') === true;
    const gliding = () => flow?.hasAttribute('data-gliding') === true;
    const now = { far, close, reduced, star, portK, art, out: zoomedOut };
    const was = applied.current;
    if (was && was.out !== zoomedOut) passed.current = true;
    let bands = false;
    if (!was || printing || !flow || !moving()) rest(now);
    else {
      write(was);
      bands = passed.current || !(was.far === far && was.close === close && was.reduced === reduced && was.star === star && was.portK === portK && was.art === art && was.out === zoomedOut);
    }
    // Asked for, the far view is held at once; no longer asked for, it is
    // let go when the view is still.
    let letGo = false;
    const farView = useFarView.getState();
    if (wantFar) farView.setHeld(true);
    else if (farView.held) {
      if (!flow || !(moving() || gliding())) farView.setHeld(false);
      else letGo = true;
    }
    if ((!bands && !letGo) || !flow) return;
    // A wheel turned slowly, or a frame slow enough to part two of its
    // steps, ends one gesture and starts the next: the classes wait for the
    // view to stay still a moment after the end too.
    let timer: number | undefined;
    const watch = new MutationObserver(() => {
      window.clearTimeout(timer);
      if (moving() || (!bands && gliding())) return;
      timer = window.setTimeout(() => {
        if (moving()) return;
        if (bands) {
          bands = false;
          rest(now);
        }
        if (letGo && !gliding()) {
          letGo = false;
          useFarView.getState().setHeld(false);
        }
        if (!bands && !letGo) watch.disconnect();
      }, ZOOM_SETTLE_MS);
    });
    watch.observe(flow, { attributes: true, attributeFilter: ['data-moving', 'data-gliding'] });
    return () => {
      window.clearTimeout(timer);
      watch.disconnect();
    };
  }, [root, far, close, reduced, star, portK, art, zoomedOut, wantFar, held, panning, printing, flowStore]);
  useEffect(() => () => useFarView.getState().setHeld(false), []);

  // Folds as the zoom crosses the line, not on every change after: a fan
  // opened from its chip, or everything opened from the menu, stays open
  // until the view goes out and comes back. The holders of one shape are
  // worked out once, however often that happens (`fanHolders`).
  useEffect(() => {
    const s = useStore.getState();
    if (!foldFans || !folding || printing || presenting) {
      s.setAutoCollapsed([]);
      return;
    }
    const page = activePage(s.doc);
    s.setAutoCollapsed(fanHolders(page.nodes, page.edges).filter((id) => !s.drill.includes(id)));
  }, [foldFans, folding, passes, structure, printing, presenting]);
  return null;
});

export function makeNote(x: number, y: number, variant: NoteNodeData['variant'] = 'plain'): TopoNode {
  const data: NoteNodeData = {
    title: variant === 'change' ? 'Change note' : undefined,
    body:
      variant === 'change'
        ? '## Pre-check\n- [ ] Baseline captured\n\n## Implementation\n- [ ] Step 1\n\n## Rollback\n- [ ] Restore config'
        : 'Note',
    variant,
    fontSize: 13,
    // Left unset on purpose: a note nobody has coloured follows the ground,
    // so a diagram drawn on black and printed on white does not carry dark
    // blocks through the middle of the page.
    locked: false,
  };
  // Tall enough for the text it starts with: a note shows what its box has
  // room for and does not scroll (the stylesheet says why), so a change
  // note made at the size of a plain one would start with its last heading
  // cut off.
  return { id: uid(), type: 'note', position: { x, y }, width: 260, height: variant === 'change' ? 250 : 160, data };
}

interface MenuState {
  x: number;
  y: number;
  items: MenuItem[];
}



/** Every link on the canvas as the points along its drawn line, in the
 *  page's own coordinates: what a selection box or a lasso is tested
 *  against. From the path each drawn link registered, so a curve, a route
 *  round a device and a straight run are each tested as they look, and
 *  nothing is asked of the engine. */
const linkLines = (): LinkLine[] => linkLinesOf(allPaths());

/** One thing done from a menu: a step of its own to undo, then the thing.
 *  These took none, so Undo skipped them and took back whatever came
 *  before, with them. */
function stepThen(edit: () => void): void {
  useStore.getState().commit();
  edit();
}

export function Canvas() {
  const wrapper = useRef<HTMLDivElement>(null);
  // The outline of a lasso being drawn, in the wrapper's own pixels.
  // The hosts every link's hit band and labels are drawn into (see edges/edgeHitLayer).
  const [hitHost, setHitHost] = useState<EdgeLayerHosts | null>(null);
  const [lasso, setLasso] = useState<Point[] | null>(null);
  const rf = useReactFlow();
  /** React Flow's own store, for cancelling a selection box it has already
   *  started when space turns the drag into a pan. */
  const rfStore = useStoreApi();

  /** Puts on the page something a person placed there: dropped from the
   *  palette, added from the canvas's menu, written by a double-click. It
   *  stays where it was put. The view a page opens at waits until there is
   *  something to fit, which on a page with nothing on it is the first
   *  thing placed: the view jumped to twice the size with that thing at its
   *  middle, the moment it landed. So the view still waited for is given up
   *  first. What arrives by itself (an import, a discovery) is still
   *  brought into view. */
  const viewDue = useRef(true);
  const placeByHand = useCallback(
    (node: TopoNode) => {
      viewDue.current = false;
      useStore.getState().addNode(node);
    },
    [],
  );

  // The selection box catches the links it is drawn across. React Flow's
  // box selects devices, and of the links only those attached to a device
  // it caught; a box drawn over a bundle of links and no device selected
  // nothing. So the box is watched: the links whose line passes through it
  // are marked while it is drawn, and selected when it is let go.
  useEffect(() => {
    let lines: LinkLine[] | null = null;
    let caught = new Set<string>();
    const mark = (next: Set<string>) => {
      for (const g of wrapper.current?.querySelectorAll('.react-flow__edge[data-id]') ?? []) {
        g.classList.toggle('is-caught', next.has(g.getAttribute('data-id') ?? ''));
      }
      caught = next;
    };
    /** The same box over a page drawn from far out, where React Flow holds
     *  no device to catch: what the box touches is marked on the far view
     *  as it is drawn, and selected when it is let go, with the links that
     *  end on it, as the box selects on a page of elements. */
    let farCaught: Set<string> | null = null;
    const farBox = (s: ReturnType<typeof rfStore.getState>, box: typeof s.userSelectionRect, before: typeof s.userSelectionRect): boolean => {
      const far = useFarView.getState();
      if (!far.far || !far.scene) {
        if (farCaught) {
          farCaught = null;
          far.setCaught(null);
        }
        return false;
      }
      if (box && s.userSelectionActive && (box.width > 0 || box.height > 0)) {
        const [tx, ty, zoom] = s.transform;
        const ids = devicesInBox(far.scene, { x: (box.x - tx) / zoom, y: (box.y - ty) / zoom, width: box.width / zoom, height: box.height / zoom });
        if (!farCaught || ids.length !== farCaught.size || ids.some((id) => !farCaught!.has(id))) {
          farCaught = new Set(ids);
          far.setCaught(farCaught);
        }
        return true;
      }
      if (box || !farCaught) return true;
      const ids = farCaught;
      farCaught = null;
      far.setCaught(null);
      const st = useStore.getState();
      const page = activePage(st.doc);
      const drawn = far.scene.at;
      st.onNodesChange(page.nodes.filter((n) => Boolean(n.selected) !== ids.has(n.id)).map((n) => ({ type: 'select' as const, id: n.id, selected: ids.has(n.id) })));
      // The links that end on what was caught, and those the box was
      // drawn across.
      const [tx, ty, zoom] = s.transform;
      const area = before ? { x1: (before.x - tx) / zoom, y1: (before.y - ty) / zoom, x2: (before.x + before.width - tx) / zoom, y2: (before.y + before.height - ty) / zoom } : null;
      const lines = area ? farLines(far.scene).filter((l) => l.bounds.maxX >= area.x1 && l.bounds.minX <= area.x2 && l.bounds.maxY >= area.y1 && l.bounds.minY <= area.y2) : [];
      const across = new Set(area ? linksThrough(lines, (p) => p.x >= area.x1 && p.x <= area.x2 && p.y >= area.y1 && p.y <= area.y2, 4 / zoom) : []);
      const on = (e: TopoEdge) => across.has(e.id) || (drawn.has(e.source) && drawn.has(e.target) && (ids.has(e.source) || ids.has(e.target)));
      const links = activePage(useStore.getState().doc).edges.filter((e) => Boolean(e.selected) !== on(e));
      if (links.length) st.onEdgesChange(links.map((e) => ({ type: 'select' as const, id: e.id, selected: on(e) })));
      // What is folded away behind what was caught, with its links.
      st.selectFolded(ids, reachNow.current);
      // Links alone: said, and the one of them opened, as on any page.
      if (ids.size === 0 && across.size > 0) {
        st.select(null, across.size === 1 ? [...across][0]! : null);
        st.sayOfDiagram(t('canvas.linksSelected', { links: t('plural.link', { count: across.size }) }), 'selection');
      }
      st.sayFolded('fold.selected');
      return true;
    };
    return rfStore.subscribe((s, before) => {
      const box = s.userSelectionRect;
      if (box === before.userSelectionRect) return;
      // A box begun lets go of what was selected, seen or not.
      if (s.userSelectionActive && !before.userSelectionActive) useStore.getState().dropFolded();
      if (farBox(s, box, before.userSelectionRect)) return;
      if (box && s.userSelectionActive && (box.width > 0 || box.height > 0)) {
        lines ??= linkLines();
        const [tx, ty, zoom] = s.transform;
        const next = new Set(linksAcrossBox(lines, { x: (box.x - tx) / zoom, y: (box.y - ty) / zoom, width: box.width / zoom, height: box.height / zoom }));
        if (next.size !== caught.size || [...next].some((id) => !caught.has(id))) mark(next);
        return;
      }
      if (box || !lines) return;
      // Let go: what was marked is selected, beside whatever the box caught
      // by its devices.
      const ids = withFoldMembers(caught, s.edges);
      lines = null;
      mark(new Set());
      const st = useStore.getState();
      // What is folded away behind a device it caught is caught with it.
      const drawnMarked = activePage(st.doc).nodes.filter((n) => n.selected && drawnNow.current.has(n.id)).map((n) => n.id);
      if (before.userSelectionActive) st.selectFolded(drawnMarked, reachNow.current);
      if (ids.size === 0) {
        st.sayFolded('fold.selected');
        return;
      }
      st.onEdgesChange(activePage(st.doc).edges.filter((e) => ids.has(e.id) && !e.selected).map((e) => ({ type: 'select' as const, id: e.id, selected: true })));
      const now = activePage(useStore.getState().doc);
      const links = now.edges.filter((e) => e.selected);
      if (!now.nodes.some((n) => n.selected)) st.select(null, links.length === 1 ? links[0]!.id : null);
      if (st.sayFolded('fold.selected')) return;
      // With devices caught beside them Delete takes those too, so both are said.
      const count = now.nodes.filter((n) => n.selected).length;
      const said = t('plural.link', { count: links.length });
      const devices = now.nodes.every((n) => !n.selected || isDevice(n));
      st.sayOfDiagram(count
        ? t('canvas.bothSelected', { objects: t(devices ? 'plural.device' : 'plural.object', { count }), links: said })
        : t('canvas.linksSelected', { links: said }), 'selection');
    });
  }, [rfStore]);
  const theme = useStore((s) => s.settings.canvasTheme);
  const ground = useStore((s) => groundFor(s.settings.canvasTheme, s.settings.ground));
  const settings = useStore((s) => s.settings);
  const telnetOff = !!useAdminPolicy()?.telnetOff;
  const blueprint = theme === BLUEPRINT_THEME;
  const titleBlock = blueprint && settings.blueprintTitleBlock;

  const [finding, setFinding] = useState(false);
  const [help, setHelp] = useState(false);
  // The command palette.
  const [palette, setPalette] = useState(false);
  // The top bar's Search opens the palette the canvas owns.
  const paletteRequest = useStore((s) => s.commandPaletteRequest);
  useEffect(() => {
    if (!paletteRequest) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    setPalette(true);
    useStore.getState().requestCommandPalette(false);
  }, [paletteRequest]);
  // A guide belongs to a held pointer: whatever ends the hold ends it too,
  // including a gesture the system cancels or the window losing focus.
  // Set when a device drag starts; whatever ends the hold clears it, and
  // no guide is drawn after that until the next drag starts — a drag that
  // React Flow keeps alive (an auto-pan at the edge of a window that lost
  // focus) would otherwise draw them again every frame.
  const guidesLive = useRef(false);
  useEffect(() => {
    const clear = (e: Event) => {
      guidesLive.current = false;
      useDragOverlay.getState().showGuides([]);
      // A selection box is ended by React Flow when the button comes up
      // over the canvas, and on nothing else: a cancelled gesture, or a
      // button let go in another window, left it drawn and following the
      // pointer, and held at the canvas's edge, the diagram scrolling on by
      // itself. So the button-up it is waiting for is given to it, and it
      // ends the box, the scrolling and the selection the box made.
      const { userSelectionRect, domNode } = rfStore.getState();
      if (e.type !== 'pointerup' && userSelectionRect) {
        const pane = domNode?.querySelector('.react-flow__pane');
        pane?.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, cancelable: true, button: 0, isPrimary: true, pointerType: 'mouse' }));
        if (rfStore.getState().userSelectionRect) rfStore.setState({ userSelectionActive: false, userSelectionRect: null });
      }
    };
    for (const ev of ['pointerup', 'pointercancel', 'blur'] as const) window.addEventListener(ev, clear);
    return () => {
      for (const ev of ['pointerup', 'pointercancel', 'blur'] as const) window.removeEventListener(ev, clear);
      // The guides are kept outside the canvas: a canvas closed mid-drag
      // does not leave them for the next one to draw.
      useDragOverlay.getState().showGuides([]);
    };
  }, [rfStore]);
  /** The devices drawn now: the page's, less what a view, a fold or a
   *  filter has taken off it. What a lasso can go round. */
  const drawnNow = useRef<ReadonlySet<string>>(new Set());
  /** The same with what is folded away behind the devices drawn: what can
   *  be selected, at any zoom (Ctrl+A, a box, a lasso). */
  const reachNow = useRef<ReadonlySet<string>>(new Set());
  /** The page as looked at: every object of the views in sight, a folded
   *  site as its box. What a fit of the whole page fits. */
  const viewedNow = useRef<readonly TopoNode[]>([]);
  /** React Flow has a device, or a selection of them, in a drag. */
  const dragHeld = useRef(false);
  /** Where the left button went down on the canvas and is still held — so
   *  space pressed a moment after the button can still turn the drag into a
   *  pan. */
  const pointerHeld = useRef<{ x: number; y: number } | null>(null);
  // The window gone from under a drag. React Flow ends a drag when the
  // button comes up and on nothing else, and a button let go in another
  // window, or behind a locked screen, never comes up here. The drag then
  // stays alive, and at the edge of the canvas so does its auto-pan: the
  // diagram scrolls on by itself, the device carried with it, for as long
  // as nobody comes back. So the drag is ended where it is, as if the
  // button had been let go: the mouse-up React Flow is waiting for is
  // given to it. A hand dragging the diagram hears the same and lets go.
  useEffect(() => {
    const letGo = () => {
      if (!dragHeld.current) return;
      const at = pointerHeld.current ?? { x: 0, y: 0 };
      window.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, cancelable: true, view: window, clientX: at.x, clientY: at.y }));
    };
    const hidden = () => {
      if (document.hidden) letGo();
    };
    window.addEventListener('blur', letGo);
    document.addEventListener('visibilitychange', hidden);
    return () => {
      window.removeEventListener('blur', letGo);
      document.removeEventListener('visibilitychange', hidden);
    };
  }, []);
  /** Space held: the pointer becomes a hand and drags the diagram. */
  const [panning, setPanning] = useState(false);
  /** Space was let go mid-drag: the hand stays until the button comes up. */
  const releaseAfterDrag = useRef(false);
  /** Alt held: the guides stand down and the drag is free-hand. Sometimes a
   *  device has to sit deliberately two pixels off, and a snap that cannot be
   *  refused is a snap that gets fought. A ref, not state — it is read inside
   *  the drag path and must not re-render the canvas per keypress. */
  const altDown = useRef(false);
  const panFrom = useRef<{
    from: { x: number; y: number; zoom: number };
    startX: number;
    startY: number;
  } | null>(null);
  /** Take the diagram in hand from this point and follow the pointer until the
   *  button comes up, wherever it goes.
   *
   *  The listeners are on the window rather than on the sheet, and both the
   *  pointer and the mouse pair are heard, because: in WebKitGTK a
   *  press of the *right* button is claimed for a context menu, after which the
   *  element gets no more pointer events for it — even with the pointer
   *  captured — so a right-button pan moved nothing at all, which is the drag a
   *  lot of people reach for first. Setting the viewport from the absolute
   *  distance travelled, not from each step, makes hearing the same movement
   *  twice harmless. */
  const grabAt = useCallback(
    (startX: number, startY: number) => {
      const from = rf.getViewport();
      panFrom.current = { from, startX, startY };
      // Each step below is a move of its own to React Flow; that they are
      // one drag is said here, for what a drag is slid by (lib/panSlide.ts).
      const flow = rfStore.getState().domNode;
      flow?.setAttribute('data-hand', '');
      const move = (ev: PointerEvent | MouseEvent) => {
        const g = panFrom.current;
        if (!g) return;
        rf.setViewport({
          x: g.from.x + (ev.clientX - g.startX),
          y: g.from.y + (ev.clientY - g.startY),
          zoom: g.from.zoom,
        });
      };
      const end = () => {
        window.removeEventListener('pointermove', move);
        window.removeEventListener('mousemove', move);
        window.removeEventListener('pointerup', end);
        window.removeEventListener('mouseup', end);
        window.removeEventListener('pointercancel', end);
        flow?.removeAttribute('data-hand');
        panFrom.current = null;
        // The space bar was let go half way through the drag; the hand waited
        // for the button, and the button is up now.
        if (releaseAfterDrag.current) {
          releaseAfterDrag.current = false;
          setPanning(false);
        }
      };
      window.addEventListener('pointermove', move);
      window.addEventListener('mousemove', move);
      window.addEventListener('pointerup', end);
      window.addEventListener('mouseup', end);
      window.addEventListener('pointercancel', end);
    },
    [rf, rfStore],
  );
  /**
   * Adds what is behind a chip, or in a folded site's box, to the selection,
   * or takes it out when all of it is in: what Ctrl or Shift and a click do
   * on a chip, which opens at a click alone. The device that carries the
   * chip is an object of its own, and is left as it is.
   */
  const toggleBehind = useCallback((id: string): void => {
    const st = useStore.getState();
    const page = activePage(st.doc);
    const held = new Set((foldsNow(st).behind.get(id) ?? []).filter((h) => reachNow.current.has(h)));
    const all = page.nodes.every((n) => !held.has(n.id) || n.selected);
    if (all) st.unselectFolded(id);
    else st.selectFolded([id], reachNow.current);
    st.sayFolded('fold.selected');
  }, []);
  /** Selects one object as drawn and nothing else: a folded site's box is
   *  the objects in it, since the box itself is none of the document's. */
  const selectAlone = useCallback((id: string): void => {
    const st = useStore.getState();
    const inside = isCollapsed(id) ? (foldsNow(st).behind.get(id) ?? []).filter((h) => reachNow.current.has(h)) : [id];
    st.selectOnly(inside.length === 1 ? inside[0]! : null, null);
    if (inside.length > 1) st.selectAll(new Set(inside));
  }, []);
  /** What a right-click on an object does to the selection. On one of
   *  several selected objects it keeps them, and the menu is for all of
   *  them; on anything else it selects that object alone, so the menu acts
   *  on what was pointed at and on nothing that happened to be selected
   *  elsewhere. A box is selected when what is in it is. */
  const selectForMenu = useCallback((id: string): void => {
    const st = useStore.getState();
    const page = activePage(st.doc);
    const chosen = page.nodes.filter((n) => n.selected);
    const inside = isCollapsed(id) ? new Set(foldsNow(st).behind.get(id) ?? []) : null;
    const keeps = inside
      ? chosen.some((n) => inside.has(n.id))
      : chosen.some((n) => n.id === id) && chosen.length + page.edges.filter((e) => e.selected).length > 1;
    if (!keeps) selectAlone(id);
  }, [selectAlone]);
  /** Where the hand was pressed, to tell a click with Shift from a drag. */
  const handPress = useRef<{ x: number; y: number } | null>(null);
  /**
   * Shift+click: what is drawn at a point of the window is added to the
   * selection, or taken out of it when it was in, as Ctrl+click does. Shift
   * is also the hand, whose sheet lies over the canvas and takes the press,
   * so what was clicked is read from under the sheet: a device or a note,
   * by its element, its ring or its name, or a link by its line; on a page
   * drawn from far out, the device at that point. Nothing there, nothing
   * changes.
   */
  const addToSelectionAt = useCallback(
    (x: number, y: number) => {
      let nodeId: string | null = null;
      let edgeId: string | null = null;
      // A chip lies over the drawing, far out as close up.
      const chip = document.elementsFromPoint(x, y).map((el) => (wrapper.current?.contains(el) ? el.closest('[data-region="cluster-chip"]') : null)).find(Boolean);
      const chipId = chip?.getAttribute('data-id');
      if (chipId) {
        toggleBehind(chipId);
        return;
      }
      const far = useFarView.getState();
      if (far.far && far.scene) {
        const at = rf.screenToFlowPosition({ x, y });
        nodeId = deviceAt(far.scene, at.x, at.y, rf.getZoom())?.id ?? null;
      } else {
        for (const el of document.elementsFromPoint(x, y)) {
          if (!wrapper.current?.contains(el) || el.classList.contains('cv-pan-sheet')) continue;
          const node = el.closest('.react-flow__node')?.getAttribute('data-id') ?? (el.closest('.cv-link-bands') ? el.getAttribute('data-node') : null);
          if (node) {
            nodeId = node;
            break;
          }
          const link = el.closest('.cv-edge-hit') ? el.getAttribute('data-id') : (el.closest('.react-flow__edge')?.getAttribute('data-id') ?? null);
          if (link) {
            edgeId = link;
            break;
          }
        }
      }
      const st = useStore.getState();
      const page = activePage(st.doc);
      if (nodeId && isCollapsed(nodeId)) toggleBehind(nodeId);
      else if (nodeId) {
        const node = page.nodes.find((n) => n.id === nodeId);
        if (!node) return;
        st.onNodesChange([{ type: 'select', id: nodeId, selected: !node.selected }]);
        if (!node.selected) st.select(nodeId, null);
      } else if (edgeId && !isFoldId(edgeId)) {
        const edge = page.edges.find((e) => e.id === edgeId);
        if (!edge) return;
        st.onEdgesChange([{ type: 'select', id: edgeId, selected: !edge.selected }]);
        if (!edge.selected) st.select(null, edgeId);
      }
    },
    [rf, toggleBehind],
  );
  // A view, not a document change: folding a site must not touch what is
  // saved, so expanding restores exactly what was there. Window state, so
  // the Arrange menu and the breadcrumb can fold and open sites too.
  const foldedGroups = useStore((s) => s.foldedGroups);
  const folded = useMemo(() => new Set(foldedGroups), [foldedGroups]);
  const setFolded = useCallback((next: Set<string> | ((was: Set<string>) => Set<string>)) => {
    const was = new Set(useStore.getState().foldedGroups);
    useStore.getState().setFoldedGroups([...(typeof next === 'function' ? next(was) : next)]);
  }, []);
  /** Folds or opens one branch, whichever list holds it: a fan folded by
   *  hand is in `collapsed`, one folded by the zoom in `autoCollapsed`. */
  const setBranchFolded = useCallback((id: string, fold: boolean) => {
    const s = useStore.getState();
    if (fold) {
      if (!s.collapsed.includes(id)) s.collapseMany([id]);
      return;
    }
    if (s.collapsed.includes(id)) s.toggleCollapsed(id);
    if (s.autoCollapsed.includes(id)) s.setAutoCollapsed(s.autoCollapsed.filter((x) => x !== id));
  }, []);
  const [menu, setMenu] = useState<MenuState | null>(null);

  const doc = useStore((s) => s.doc);
  const bundledIcons = useStore((s) => s.bundledIcons);
  const canPaste = useStore((s) => s.canPaste);
  const iconLibrary = useStore((s) => s.iconLibrary);
  const presenting = useStore((s) => s.presenting);
  // The page being drawn — this component renders exactly one.
  const pg = activePage(doc);
  // Whether a fit of the page folds its fans, and so draws the breadcrumb.
  useLayoutEffect(() => {
    setFitFolds(() => {
      const st = useStore.getState();
      const page = activePage(st.doc);
      return st.settings.foldFans && !st.printing && !st.presenting && page.nodes.length > SMALL_PAGE && fanHolders(page.nodes, page.edges).some((id) => !st.drill.includes(id));
    });
    return () => setFitFolds(() => false);
  }, []);
  // A large page is fitted here, before anything of it is drawn: what the
  // fitted view folds away or draws from far out is then never drawn as
  // elements first, which was most of what opening one took. Any other
  // page is given the same view as soon as it has something on it.
  const [opening, setOpening] = useState(() => activePage(useStore.getState().doc).nodes.length >= FAR_VIEW_MIN);
  // Worked out from the document as it is now: a page turned to is given
  // its view before it is drawn.
  const openingFit = useCallback(() => {
    const { width, height, minZoom } = rfStore.getState();
    const st = useStore.getState();
    const page = activePage(st.doc);
    const viewed = pageViewNodes(page.nodes, page.canvas, new Set(st.foldedGroups), st.printing);
    const gap = 2 * 1.15384615 * (parseFloat(getComputedStyle(document.documentElement).fontSize) || 13);
    const scale = overviewScale(width, height);
    const overview = st.settings.minimap ? { width: OVERVIEW.width * scale + gap, height: OVERVIEW.height * scale + gap } : null;
    const { canvasTheme, blueprintTitleBlock } = st.settings;
    const padding = openingPadding(0.1, height, canvasTheme === BLUEPRINT_THEME && blueprintTitleBlock);
    return openingView(drawnBoxes(viewed, page.edges, page.canvas.nodeStyle), { width, height }, overview, minZoom, padding);
  }, [rfStore]);
  const openAt = useCallback(() => {
    if (!viewDue.current) return;
    viewDue.current = false;
    const fitted = showFit(rf, openingFit);
    const st = useStore.getState();
    const page = activePage(st.doc);
    // The fans fold for the view the page opens at, as the zoom would
    // fold them a moment after.
    if (page.nodes.length >= FAR_VIEW_MIN && fitted && fitted.zoom < AUTO_FOLD_ZOOM && st.settings.foldFans && !st.printing && !st.presenting) {
      st.setAutoCollapsed(fanHolders(page.nodes, page.edges).filter((id) => !st.drill.includes(id)));
    }
    setOpening(false);
  }, [rf, openingFit]);
  usePageViews(viewDue, openAt, pointerHeld);

  const onDrop = useCallback(
    (event: React.DragEvent) => {
      event.preventDefault();
      const raw = event.dataTransfer.getData('application/corelens');
      if (!raw) return;
      const position = rf.screenToFlowPosition({ x: event.clientX, y: event.clientY });
      const node = nodeForDrop(raw, position.x, position.y, {
        makeDeviceNode,
        makeNote,
        // The user's own folder first, so an id clash resolves to their
        // icon; the bundled set backs it, then whatever this
        // project has captured from its own canvas.
        iconLibrary: [...iconLibrary, ...bundledIcons, ...(doc.customShapes ?? [])],
        // What the person said each imported icon stands for.
        iconClasses: useStore.getState().iconClasses,
      });
      if (node) placeByHand(node);
    },
    [rf, iconLibrary, bundledIcons, doc.customShapes, placeByHand],
  );

  /** The two devices selected, the one right-clicked among them: the
   *  ends of a path to diagnose. */
  const pairForPath = (nodeId: string): [string, string] | null => {
    const chosen = pg.nodes.filter((n) => n.selected && isDevice(n));
    if (chosen.length !== 2 || !chosen.some((n) => n.id === nodeId)) return null;
    const [a, b] = chosen.map((n) => String((n.data as DeviceNodeData).label ?? ''));
    return a && b ? [a, b] : null;
  };

  const nodeMenu = (nodeId: string): MenuItem[] => {
    // A folded box stands for objects rather than being one. Offering to
    // duplicate or delete it would act on an id that is not in the document.
    if (isCollapsed(nodeId)) {
      return [
        {
          label: 'Open this group',
          onSelect: () =>
            setFolded((was) => {
              const next = new Set(was);
              next.delete(groupIdOf(nodeId));
              return next;
            }),
        },
      ];
    }
    const node = pg.nodes.find((n) => n.id === nodeId);
    // A device, and not a section, a boundary or a shape drawn like one:
    // only a device is connected to, read, diagnosed or asked its neighbours.
    const isADevice = Boolean(node && isDevice(node));
    const locked = Boolean((node?.data as { locked?: boolean } | undefined)?.locked);
    const maintenance = Boolean((node?.data as DeviceNodeData | undefined)?.maintenance);
    const members = useStore.getState().groupMembers(nodeId);
    const selectedCount = pg.nodes.filter((n) => n.selected).length;
    const backupsOfSelection = node?.selected && selectedCount > 1 ? selectionTargets(pg.nodes.filter((n) => n.selected)) : [];
    // The devices of the selection this one is part of: with several, the
    // device actions are offered for all of them beside the one pointed at.
    const selectedDevices = isDesktop && node?.selected && selectedCount > 1 ? devicesAmong(pg.nodes.filter((n) => n.selected)) : [];
    const several = selectedDevices.length > 1;
    const namesToDiagnose = several ? diagnoseNames(selectedDevices) : [];
    // The same target a device's own primary check is aimed at, so
    // "where is this actually going" traces the address being monitored,
    // not just whichever address happens to be listed first. The trace is
    // the Tracert tab's: it opens with this address and runs from here.
    // Not offered while presenting, which hides the dock it would run in.
    const nodeProbes = doc.probes.filter((p) => p.objectId === nodeId);
    const primaryTarget = (nodeProbes.find((p) => p.isPrimary) ?? nodeProbes[0])?.target.trim();
    return [
      { label: 'Edit properties', onSelect: () => useStore.getState().select(nodeId, null) },
      // This device, or the selection it is part of, and its neighbours.
      ...[1, 2].map((hops) => ({
        label: `Focus on ${selectedCount > 1 && node?.selected ? 'the selection' : 'this'} — ${t('plural.link', { count: hops })} out`,
        onSelect: () => useStore.getState().setFocus({ ids: selectedCount > 1 && node?.selected ? pg.nodes.filter((n) => n.selected).map((n) => n.id) : [nodeId], hops }),
      })),
      ...(primaryTarget && !presenting
        ? [{ label: 'Traceroute', onSelect: () => useStore.getState().requestTracert(primaryTarget) }]
        : []),
      // Fold what hangs off this device into it. Offered only when
      // there is something to fold — a leaf holds nothing, and an action that
      // does nothing is worse than an absent one. The label counts first, so
      // nobody has to try it to find out what it takes.
      ...(node?.type === 'device' &&
      (collapsed.includes(nodeId) || worthCollapsing(nodeId, pg.nodes, pg.edges))
        ? [
            {
              label: collapseLabel(nodeId, pg.nodes, pg.edges, new Set(collapsed)),
              onSelect: () => {
                const was = collapsed.includes(nodeId);
                const what = nodesInWords(foldedNodes(nodeId, pg.nodes, pg.edges));
                setBranchFolded(nodeId, !was);
                useStore.getState().sayOfDiagram(
                  was
                    ? `Expanded — ${what} back on the page.`
                    : `Collapsed — ${what} folded into this one. Nothing was deleted.`,
                );
              },
            },
          ]
        : []),
      ...(collapsed.length > 0
        ? [
            {
              label: `Expand everything — ${collapsed.length} collapsed`,
              onSelect: () => {
                useStore.getState().expandAll();
                useStore.getState().sayOfDiagram('Everything is expanded.');
              },
            },
          ]
        : []),
      // Every way to reach the device, in one place.
      ...submenu(t('menu.connect'), [
      // A shell on this device, in the panel, beside the others.
        // Or in the terminal the machine already has. Which one the
        // plain entry does is a setting, and the other is always offered too —
        // a preference should not take a choice away.
        ...(node && isADevice && isDesktop
          ? (settings.terminal.openWith === 'external'
              ? [
                  { label: t('ssh.connect'), onSelect: () => void openSshElsewhere(node.data as DeviceNodeData) },
                  { label: t('ssh.panel'), onSelect: () => void openSsh(nodeId, node.data as DeviceNodeData) },
                ]
              : [
                  { label: t('ssh.connect'), onSelect: () => void openSsh(nodeId, node.data as DeviceNodeData) },
                  { label: t('ssh.external'), onSelect: () => void openSshElsewhere(node.data as DeviceNodeData) },
                ])
          : []),
        // Every selected device at once, a tab each, held to a handful.
        ...(several
          ? [{ label: sshTheseLabel(selectedDevices), onSelect: () => void openSshMany(selectedDevices) }]
          : []),
        // Telnet, for a device that offers nothing better; never instead of SSH.
        ...(node && isADevice && isDesktop
          ? [{
              label: t('telnet.connect'),
              onSelect: () => void openTelnet(nodeId, node.data as DeviceNodeData),
              // An administrator's policy can turn telnet off; the entry stays, and says why.
              disabled: telnetOff,
              note: <ManagedNote policyKey="telnet" />,
            }]
          : []),
        // PowerShell on a Windows server, for a device drawn as a server.
        ...(node && isADevice && isDesktop && drawnAsServer((node.data as DeviceNodeData).deviceType)
          ? [{ label: t('windowsServer.connect'), onSelect: () => void openServer(nodeId, node.data as DeviceNodeData) }]
          : []),
        // The cable in its console port. The port is found, not asked for.
        ...(node && isADevice && isDesktop
          ? [{ label: t('console.toDevice'), onSelect: () => void openConsole('', { nodeId, data: node.data as DeviceNodeData }) }]
          : []),
        // What this one device says it is — model, serial, software — asked
        // of it alone. Not a crawl, and nothing else is contacted.
        ...(node && isADevice && isDesktop
          ? [{ label: t('deviceInfo.get'), onSelect: () => void getDeviceInfo(nodeId, node.data as DeviceNodeData) }]
          : []),
        // Who LLDP and CDP say is on its ports, to tick and add to the page.
        ...(node && isADevice && isDesktop
          ? [{ label: t('neighbours.menu'), onSelect: () => openNeighbours(nodeId) }]
          : []),
        // Through a neighbour, for a device this machine cannot reach and the
        // device next to it can: one entry per linked device with an address.
        ...(node && isADevice && isDesktop
          ? jumpCandidates(nodeId, pg.nodes, pg.edges).map((via) => ({
              label: t('ssh.through', { via: via.label }),
              onSelect: () => void openSsh(nodeId, node.data as DeviceNodeData, { address: via.address, label: via.label, port: via.port }),
            }))
          : []),
      ]),
      // What the AI and Diagnose can say about it.
      ...submenu(t('menu.askDiagnose'), [
      ...(node?.type === 'device' && isDesktop
          ? [{ label: t('aiChat.askDevice'), onSelect: () => useStore.getState().askAi(deviceContext(node.data as DeviceNodeData)) }]
          : []),
        ...(node && isADevice && isDesktop
          ? [{ label: t('diagnose.device'), onSelect: () => useStore.getState().requestDiagnose(diagnoseArgs.devices([String((node.data as DeviceNodeData).label)]), true) }]
          : []),
        ...(node && isADevice && isDesktop
          ? [{ label: t('advisories.checkDeviceMenu'), onSelect: () => checkAdvisories([advisoryDeviceOf(node.id, node.data as DeviceNodeData)]) }]
          : []),
        ...(node && isADevice && isDesktop && pairForPath(node.id)
          ? [{ label: t('diagnose.path'), onSelect: () => { const [a, b] = pairForPath(node.id) ?? []; if (a && b) useStore.getState().requestDiagnose(diagnoseArgs.path(a, b), false); } }]
          : []),
        // The same three for the whole selection.
        ...(several
          ? [
              { label: t('aiChat.askThese', { count: selectedDevices.length }), onSelect: () => useStore.getState().askAi(devicesContext(selectedDevices.map((d) => d.data))) },
              ...(namesToDiagnose.length > 0
                ? [{ label: t('diagnose.these', { count: namesToDiagnose.length }), onSelect: () => useStore.getState().requestDiagnose(diagnoseArgs.devices(namesToDiagnose), true) }]
                : []),
              { label: t('advisories.checkThese', { count: selectedDevices.length }), onSelect: () => checkAdvisories(selectedDevices.map((d) => advisoryDeviceOf(d.id, d.data))) },
            ]
          : []),
      ]),
      // The selection's devices, ticked in the Backups tab in one go.
      ...(isDesktop && node?.selected && selectedCount > 1 && backupsOfSelection.length > 0
        ? [{
            label: t(selectionLacksAddress(pg.nodes.filter((n) => n.selected)) ? 'backup.ofThese' : 'backup.these', { count: backupsOfSelection.length }),
            onSelect: () => useStore.getState().requestBackup(backupsOfSelection),
          }]
        : []),
      {
        label: 'Duplicate',
        onSelect: () => {
          if (!node) return;
          // The object the menu was opened on, alone, unless it is one of
          // those selected, when the menu was for all of them: every one
          // and the links between them, as Ctrl+D copies them.
          const st = useStore.getState();
          const chosen = Boolean(activePage(st.doc).nodes.find((n) => n.id === nodeId)?.selected);
          st.duplicate(chosen ? undefined : [nodeId]);
        },
      },
      // A look taken from this shape, put on the selection — or on this
      // shape alone when it is not part of one.
      {
        label: t('bulk.copyStyle'),
        onSelect: () => {
          if (useStore.getState().copyStyle(nodeId)) useStore.getState().setStatusMessage(t('bulk.styleCopied'));
        },
      },
      ...([false, true] as const).map((withSize) => ({
        label: withSize ? t('bulk.pasteStyleAndSize') : t('bulk.pasteStyle'),
        disabled: !useStore.getState().copiedStyle,
        onSelect: () => {
          const st = useStore.getState();
          const ids = node?.selected ? activePage(st.doc).nodes.filter((n) => n.selected).map((n) => n.id) : [nodeId];
          const got = st.pasteStyle(ids, withSize);
          st.setStatusMessage(
            [
              got.changed > 0 ? t('bulk.stylePasted', { count: got.changed }) : t('bulk.styleUnchanged'),
              got.skipped > 0 ? t('bulk.lockedSkipped', { count: got.skipped }) : '',
            ].filter(Boolean).join(' '),
          );
        },
      })),
      ...(node?.type === 'device'
        ? [
            {
              label: 'Save to shape library',
              onSelect: () => {
                const d = node.data as DeviceNodeData;
                useStore.getState().saveCustomShape(nodeId, d.label || DEVICE_LABEL[d.deviceType]);
              },
            },
          ]
        : []),
      {
        label: maintenance ? 'Clear maintenance' : 'Set maintenance',
        onSelect: () => stepThen(() => useStore.getState().updateNodeData(nodeId, { maintenance: !maintenance })),
      },
      {
        label: locked ? 'Unlock' : 'Lock',
        onSelect: () => stepThen(() => useStore.getState().updateNodeData(nodeId, { locked: !locked })),
      },
      ...submenu(t('menu.lineUp'), selectedCount > 1
        ? ([
            ['left', 'Line up their left edges'],
            ['centre', 'Line up their centres'],
            ['right', 'Line up their right edges'],
            ['top', 'Line up their tops'],
            ['middle', 'Line up their middles'],
            ['bottom', 'Line up their bottoms'],
            ['across', 'Even the gaps across'],
            ['down', 'Even the gaps down'],
          ] as const).map(([how, label]) => ({
            label,
            onSelect: () => {
              arrangeSelection(how);
            },
          }))
        : []),
      ...(members.length > 1
        ? [
            {
              label: `Fold this group into one box (${members.length} objects)`,
              onSelect: () => {
                const group = (
                  pg.nodes.find((n) => n.id === nodeId)?.data as { groupId?: string }
                )?.groupId;
                if (group) setFolded((was) => new Set(was).add(group));
              },
            },
            {
              label: `Ungroup (${members.length} objects)`,
              onSelect: () => useStore.getState().ungroup(nodeId),
            },
          ]
        : selectedCount > 1
          ? [{ label: `Group ${selectedCount} objects`, onSelect: () => useStore.getState().groupSelected() }]
          : []),
      { label: selectedCount > 1 && node?.selected ? t('canvas.boxAroundSelection') : t('canvas.boxAroundThis'), onSelect: () => boxAround(nodeId) },
      // The whole selection when this is part of one.
      { label: 'Bring to front (Ctrl+Shift+])', onSelect: () => reorder(nodeId, 'front') },
      { label: 'Bring forward (Ctrl+])', onSelect: () => reorder(nodeId, 'forward') },
      { label: 'Send backward (Ctrl+[)', onSelect: () => reorder(nodeId, 'backward') },
      { label: 'Send to back (Ctrl+Shift+[)', onSelect: () => reorder(nodeId, 'back') },
      {
        label: 'Delete',
        danger: true,
        onSelect: () => {
          // The object the menu was opened on, alone, unless it is one of
          // several selected, when the menu was for all of them.
          const st = useStore.getState();
          if (!activePage(st.doc).nodes.find((n) => n.id === nodeId)?.selected) st.selectOnly(nodeId, null);
          st.deleteSelected();
        },
      },
    ];
  };

  /** Restacks an object — or the selection it belongs to — as one undo step.
   *  */
  const reorder = useCallback(
    (nodeId: string | null, how: Restack) => {
      const selected = pg.nodes.filter((n) => n.selected).map((n) => n.id);
      const ids = new Set(nodeId && !selected.includes(nodeId) ? [nodeId] : selected);
      const nodes = restack(pg.nodes, ids, how);
      if (sameOrder(nodes, pg.nodes)) return;
      useStore.getState().commit();
      useStore.setState((s) => ({ doc: withPage(s.doc, { nodes }), dirty: true }));
    },
    [pg.nodes],
  );

  /** A box round an object — or the selection it belongs to — drawn to fit
   *  and put under everything, as one undo step. */
  const boxAround = useCallback(
    (nodeId: string | null) => {
      const selected = pg.nodes.filter((n) => n.selected).map((n) => n.id);
      const ids = new Set(nodeId && !selected.includes(nodeId) ? [nodeId] : selected);
      const frame = frameAround(pg.nodes, ids, { grid: GRID_STEP });
      if (!frame) return;
      const box = makeDeviceNode('rounded', frame.x, frame.y);
      box.width = frame.width;
      box.height = frame.height;
      (box.data as DeviceNodeData).label = '';
      useStore.getState().commit();
      useStore.setState((s) => ({ doc: withPage(s.doc, { nodes: withBoxAtBack(activePage(s.doc).nodes, box) }), dirty: true }));
      useStore.getState().setStatusMessage(t('canvas.boxed', { count: ids.size }));
    },
    [pg.nodes],
  );

  const manyLinks = useMemo(() => pg.edges.filter((e) => e.selected).length > 1, [pg.edges]);

  const edgeMenu = (edgeId: string): MenuItem[] => {
    const edge = pg.edges.find((e) => e.id === edgeId);
    // One of several selected links: what is offered first is for them all.
    const together = edge?.selected ? pg.edges.filter((e) => e.selected).length : 0;
    if (together > 1) {
      return [
        { label: t('canvas.deleteLinks', { count: together }), danger: true, onSelect: () => useStore.getState().deleteSelected() },
        { label: 'Edit link properties', onSelect: () => useStore.getState().select(null, edgeId) },
      ];
    }
    const data = edge?.data;
    const end = (id: string | undefined) => {
      const n = pg.nodes.find((x) => x.id === id);
      return String((n?.data as DeviceNodeData | undefined)?.label ?? 'a device');
    };
    return [
      { label: 'Edit link properties', onSelect: () => useStore.getState().select(null, edgeId) },
      ...(isDesktop && edge
        ? [{ label: t('aiChat.askLink'), onSelect: () => useStore.getState().askAi(linkContext(end(edge.source), data?.sourcePortLabel, end(edge.target), data?.targetPortLabel)) }]
        : []),
      ...(isDesktop && edge
        ? [{ label: t('diagnose.link'), onSelect: () => useStore.getState().requestDiagnose(diagnoseArgs.link(end(edge.source), end(edge.target)), true) }]
        : []),
      ...(isLogicalLink(data)
        ? [{ label: t('drawn.hideLogical', { count: logicalLinks(pg.edges) }), onSelect: () => hideLogicalLinks(true) }]
        : []),
      {
        label: 'Reverse flow direction',
        onSelect: () =>
          stepThen(() =>
            useStore.getState().updateEdgeData(edgeId, {
              direction: data?.direction === 'forward' ? 'reverse' : 'forward',
            }),
          ),
      },
      {
        label: 'Cycle path type',
        onSelect: () => {
          const order = ['smoothstep', 'bezier', 'step', 'straight', 'auto'] as const;
          const current = (data?.pathType === 'avoid' ? 'auto' : data?.pathType ?? 'smoothstep') as (typeof order)[number];
          const next = order[(order.indexOf(current) + 1) % order.length]!;
          stepThen(() => useStore.getState().updateEdgeData(edgeId, { pathType: next }));
        },
      },
      // Hand a link back to auto-routing.
      ...(data?.waypoints?.length
        ? [{ label: 'Reset routing', onSelect: () => stepThen(() => useStore.getState().updateEdgeData(edgeId, { waypoints: [] })) }]
        : []),
      // Back to the look the operator chose — colour, path, flow,
      // width, line style — leaving the ports, label and health rule alone.
      {
        label: 'Reset to default style',
        onSelect: () => {
          useStore.getState().commit();
          useStore.getState().updateEdgeData(edgeId, resetToDefault(pg.canvas.linkStyle));
        },
      },
      {
        label: 'Save this style as the default',
        onSelect: () => {
          if (!data) return;
          useStore.getState().setDefaultLinkStyle(styleOf(data));
          useStore.getState().setStatusMessage('New links will look like this one, on every page.');
        },
      },
      {
        label: data?.maintenance ? 'Clear maintenance' : 'Set maintenance',
        onSelect: () => stepThen(() => useStore.getState().updateEdgeData(edgeId, { maintenance: !data?.maintenance })),
      },
      {
        label: 'Delete',
        danger: true,
        onSelect: () => {
          const st = useStore.getState();
          if (!activePage(st.doc).edges.find((x) => x.id === edgeId)?.selected) st.selectOnly(null, edgeId);
          st.deleteSelected();
        },
      },
    ];
  };

  const paneMenu = (clientX: number, clientY: number): MenuItem[] => {
    const p = rf.screenToFlowPosition({ x: clientX, y: clientY });
    return [
      { label: 'Add note', onSelect: () => placeByHand(makeNote(p.x, p.y)) },
      { label: 'Add change note', onSelect: () => placeByHand(makeNote(p.x, p.y, 'change')) },
      { label: 'Add sticky note', onSelect: () => placeByHand(makeNote(p.x, p.y, 'sticky')) },
      // A container is a section: a frame that holds devices and is not
      // one, so it is counted nowhere, has no check and no device action.
      { label: 'Add container', onSelect: () => placeByHand(makeDeviceNode('zone', p.x, p.y)) },
      {
        label: 'Paste in place (Ctrl+Shift+V)',
        disabled: !canPaste(),
        onSelect: () => useStore.getState().pasteInPlace(),
      },
      { label: 'Fit view', onSelect: () => fitEverything() },
      { label: 'Zoom to selection', onSelect: () => zoomToSelection() },
      {
        label: doc.gridSnap ? 'Stop snapping to the grid (Ctrl+Shift+G)' : 'Snap to the grid (Ctrl+Shift+G)',
        onSelect: () => useStore.getState().setGridSnap(!doc.gridSnap),
      },
      { label: 'Save this view', onSelect: () => saveViewpoint() },
      ...(pg.canvas.viewpoints ?? []).map((v, i) => ({
        label: `Go to ${v.name}${i < 9 ? ` (Alt+${i + 1})` : ''}`,
        onSelect: () => void goToViewpoint(i),
      })),
      ...(pg.canvas.viewpoints ?? []).map((v) => ({
        label: `Forget ${v.name}`,
        onSelect: () =>
          useStore.getState().setCanvas({ viewpoints: (pg.canvas.viewpoints ?? []).filter((x) => x.id !== v.id) }),
      })),
      { label: 'Present (F5)', onSelect: () => useStore.getState().setPresenting(true) },
      {
        label: pg.canvas.minimapHealth ? 'Draw the minimap plain' : 'Colour the minimap by health',
        onSelect: () => useStore.getState().setCanvas({ minimapHealth: !pg.canvas.minimapHealth }),
      },
      {
        label: 'Fit page to content',
        onSelect: () => {
          // The one deliberate shrink. Growth is automatic; going back is not,
          // because a sheet that snaps smaller on its own makes the layout
          // jump under the pointer.
          fitPageToContent();
          fitEverything();
        },
      },
      { label: 'Find a device…', onSelect: () => setFinding(true) },
      ...(folded.size > 0
        ? [
            {
              label: `Open all folded groups (${folded.size})`,
              onSelect: () => setFolded(new Set()),
            },
          ]
        : []),
      // The grid (lines, dots or none) is the strip's Grid menu's, which
      // keeps its two stored values in step.
      {
        label:
          (pg.canvas.nodeStyle ?? 'glyph') === 'glyph'
            ? 'Draw devices as cards'
            : 'Draw devices as symbols',
        onSelect: () =>
          useStore.getState().setCanvas({
            nodeStyle: (pg.canvas.nodeStyle ?? 'glyph') === 'glyph' ? 'card' : 'glyph',
          }),
      },
      // The drawn diagram checked against its own devices: each asked who
      // is on its ports, and nobody else contacted.
      ...(isDesktop
        ? [
            { label: t('drawn.fill'), onSelect: () => void fillDrawnFromDevices() },
            ...(pg.edges.some((e) => (e.data as LinkData | undefined)?.drawnCheck !== undefined)
              ? [{ label: t('drawn.clear'), onSelect: () => clearDrawnFromDevices() }]
              : []),
          ]
        : []),
      ...(pg.edges.some((e) => (e.data as LinkData | undefined)?.linkKind === 'management')
        ? [{
            label: pg.canvas.hideManagement ? t('drawn.showManagement') : t('drawn.hideManagement'),
            onSelect: () => useStore.getState().setCanvas({ hideManagement: !pg.canvas.hideManagement }),
          }]
        : []),
      ...(logicalLinks(pg.edges) > 0
        ? [{
            label: t(pg.canvas.hideLogical ? 'drawn.showLogical' : 'drawn.hideLogical', { count: logicalLinks(pg.edges) }),
            onSelect: () => hideLogicalLinks(!pg.canvas.hideLogical),
          }]
        : []),
      {
        // Every link back on the page's default path, routed afresh.
        label: 'Re-route all links',
        onSelect: () => {
          const n = useStore.getState().rerouteAll();
          useStore.getState().sayOfDiagram(n === 0 ? 'No links to re-route.' : `Re-routed ${t('plural.link', { count: n })} on the page's default path. Undo puts them back.`);
        },
      },
      // The layouts and the device colouring are in the canvas strip: the
      // layout menu beside Arrange by layer, and the Colour menu.
      {
        // Outline or solid glyphs for the whole page.
        label: (pg.canvas.glyphVariant ?? 'outline') === 'solid' ? 'Draw devices as outlines' : 'Draw devices as solid tiles',
        onSelect: () =>
          useStore.getState().setCanvas({ glyphVariant: (pg.canvas.glyphVariant ?? 'outline') === 'solid' ? 'outline' : 'solid' }),
      },
      {
        label: (pg.canvas.lineJumps ?? true) ? 'Stop hopping crossed links' : 'Hop crossed links',
        onSelect: () =>
          useStore.getState().setCanvas({ lineJumps: !(pg.canvas.lineJumps ?? true) }),
      },
      {
        // Three or more parallel links drawn as one line with a count. The
        // one switch for it; the status line says what folding leaves drawn
        // and what an export does with it.
        label: pg.canvas.foldParallel ? t('canvas.unfoldParallel') : t('canvas.foldParallel'),
        onSelect: () => {
          const fold = !pg.canvas.foldParallel;
          useStore.getState().setCanvas({ foldParallel: fold });
          useStore.getState().setStatusMessage(t(fold ? 'canvas.foldedParallel' : 'canvas.unfoldedParallel'));
        },
      },
      {
        label: t('canvas.releaseLinks'),
        onSelect: () => {
          const freed = useStore.getState().unpinLinks();
          useStore.getState().sayOfDiagram(freed === 0 ? t('canvas.linksFollow') : t('canvas.linksReleased', { count: freed }));
        },
      },
      {
        label: 'Group each subnet together',
        onSelect: () => {
          const { groups, ungrouped } = useStore.getState().groupBySubnet();
          useStore.getState().sayOfDiagram(
            groups === 0
              ? 'Nothing to group — no two devices share a /24.'
              : `Grouped ${t('plural.subnet', { count: groups })}. Dragging one device now moves its whole subnet.` +
                (ungrouped ? ` ${t('plural.device', { count: ungrouped })} left ungrouped.` : ''),
          );
        },
      },
      // The overview box is shown and hidden by its button in the strip.
    ];
  };

  /** Double-click on bare canvas puts text where you clicked and starts
   *  typing. Every drawing tool does this, and the alternative — find the
   *  palette, drag a text shape out, double-click it — is three steps to
   *  write a word.
   *
   *  A native listener in the capture phase, because React Flow does not let
   *  a double-click on the pane reach anything above it: the React handler on
   *  the wrapper never ran, and nothing said why. */
  useEffect(() => {
    const el = wrapper.current;
    if (!el) return;
    const write = (event: MouseEvent) => {
      const target = event.target as HTMLElement | null;
      // Only on the canvas itself. Double-clicking a device renames it, and
      // dropping a text box on the thing being renamed is a surprise.
      if (!target?.classList.contains('react-flow__pane')) return;
      const at = rf.screenToFlowPosition({ x: event.clientX, y: event.clientY });
      // From far out a double-click goes in: to the device under it, which
      // it selects, or to the spot, close enough to read. Text written at
      // that distance would be a speck nobody meant to leave.
      const far = useFarView.getState();
      if (far.far) {
        const hit = far.scene ? deviceAt(far.scene, at.x, at.y, rf.getZoom()) : null;
        if (hit) selectAlone(hit.id);
        void rf.setCenter(hit ? hit.x + hit.w / 2 : at.x, hit ? hit.y + hit.h / 2 : at.y, { zoom: 1, duration: 250 });
        return;
      }
      const node = makeDeviceNode('text', at.x - 60, at.y - 14);
      (node.data as DeviceNodeData).label = 'Text';
      node.width = 140;
      node.height = 30;
      placeByHand(node);
      useStore.getState().beginEditing(node.id);
    };
    el.addEventListener('dblclick', write, true);
    return () => el.removeEventListener('dblclick', write, true);
  }, [rf, placeByHand, selectAlone]);

  /** Fits the view to what the page draws, or to the objects named, from
   *  where the document has them. React Flow's own fit reads the devices
   *  it holds, and of a large page drawn from far out it holds none. */
  const fitDrawn = useCallback(
    (padding: number, opts: { maxZoom?: number; duration?: number; ids?: ReadonlySet<string> } = {}) => {
      const fit = () => {
        const page = activePage(useStore.getState().doc).nodes;
        const b = boundsOf(opts.ids ? page.filter((n) => opts.ids!.has(n.id)) : viewedNow.current);
        const { width, height, minZoom, maxZoom } = rfStore.getState();
        return b && width && height ? fitFor(b, width, height, fitPadding(padding, height, true), opts.maxZoom ?? maxZoom, minZoom) : null;
      };
      // The page fitted whole is fitted again as the canvas changes size;
      // some objects brought into view stay in the middle of it.
      if (!opts.ids) showFit(rf, fit, opts.duration);
      else {
        const view = fit();
        if (view) void rf.setViewport(view, opts.duration ? { duration: opts.duration } : undefined);
      }
    },
    [rf, rfStore],
  );

  // The title block comes with a press, over a view that was fitted without
  // it. Where the whole drawing was in view and part of it is now under the
  // block, it is fitted again, no closer than it was; a view somebody had
  // moved in is theirs and stays.
  const hadTitle = useRef(titleBlock);
  useEffect(() => {
    const comes = titleBlock && !hadTitle.current;
    hadTitle.current = titleBlock;
    if (!comes) return;
    const timer = window.setTimeout(() => {
      const el = wrapper.current;
      const block = el?.querySelector('.cv-bp-title:not([data-crowded])')?.getBoundingClientRect();
      const pane = el?.querySelector('.react-flow')?.getBoundingClientRect();
      const b = boundsOf(viewedNow.current);
      if (!block || !pane || !b) return;
      const zoom = rf.getZoom();
      const at = rf.flowToScreenPosition({ x: b.x, y: b.y });
      const end = rf.flowToScreenPosition({ x: b.x + b.width, y: b.y + b.height });
      if (at.x < pane.left || at.y < pane.top || end.x > pane.right || end.y > pane.bottom) return;
      const under = viewedNow.current.some((n) => {
        const p = rf.flowToScreenPosition(n.position);
        const w = (n.width ?? n.measured?.width ?? 76) * zoom;
        // The name hangs under it, with an address where that is shown.
        const h = ((n.height ?? n.measured?.height ?? 76) + 40) * zoom;
        return p.x < block.right && p.x + w > block.left && p.y < block.bottom && p.y + h > block.top;
      });
      if (!under) return;
      fitDrawn(0.1, { maxZoom: zoom, duration: 150 });
      fittedInstead(openingFit);
    }, 60);
    return () => window.clearTimeout(timer);
  }, [titleBlock, rf, fitDrawn, openingFit]);

  /** Fit the sheet, not just what is on it.
   *
   *  Fitting to the devices alone puts the page edge off-screen, so the one
   *  thing that says where the drawing surface is cannot be seen. When the
   *  page is off, there is nothing to fit but the devices. */
  const fitEverything = useCallback(() => {
    if (!(activePage(useStore.getState().doc).canvas.sheet ?? true)) {
      // A fit keeps the old ceiling: the wheel's walls were opened, and
      // unbounded fitting turns two close devices into a monitor-filling
      // glyph.
      fitDrawn(0.2, { maxZoom: 2 });
      return;
    }
    showFit(rf, () => {
      // The same rect the page renderer draws — one function, not two copies.
      const sheet = drawnSheet(useStore.getState());
      const { width, height, minZoom } = rfStore.getState();
      return width && height ? fitFor({ x: sheet.x, y: sheet.y, width: sheet.w, height: sheet.h }, width, height, fitPadding(0.08, height), 2, minZoom) : null;
    });
  }, [rf, rfStore, fitDrawn]);

  // A layout undone takes the view back with it.
  const nodesWere = useRef(pg.nodes);
  useEffect(() => {
    const was = nodesWere.current;
    nodesWere.current = pg.nodes;
    viewWithStep(was, pg.nodes, rf);
  }, [pg.nodes, rf]);

  /** Fit what is selected, not the whole sheet. */
  const zoomToSelection = useCallback(() => {
    const sel = pg.nodes.filter((n) => n.selected);
    if (sel.length === 0) {
      useStore.getState().setStatusMessage('Select something to zoom to.');
      return;
    }
    let x1 = Infinity;
    let y1 = Infinity;
    let x2 = -Infinity;
    let y2 = -Infinity;
    for (const n of sel) {
      const w = n.width ?? n.measured?.width ?? 76;
      const h = n.height ?? n.measured?.height ?? 76;
      x1 = Math.min(x1, n.position.x);
      y1 = Math.min(y1, n.position.y);
      x2 = Math.max(x2, n.position.x + w);
      y2 = Math.max(y2, n.position.y + h);
    }
    rf.fitBounds({ x: x1, y: y1, width: x2 - x1, height: y2 - y1 }, { padding: 0.3 });
    if (rf.getZoom() > 2) rf.zoomTo(2);
  }, [pg.nodes, rf]);

  /** What the palette can do after `>`. */
  const paletteCommands: PaletteCommand[] = useMemo(() => {
    const s = useStore.getState;
    const tab = (id: string, label: string): PaletteCommand => ({ id: `tab-${id}`, label: `Open ${label}`, hint: 'Bottom panel', run: () => s().requestPanelTab(id) });
    return [
      { id: 'fit', label: 'Fit the page', run: () => fitEverything() },
      { id: 'zoom-sel', label: 'Zoom to selection', run: () => zoomToSelection() },
      { id: 'find', label: 'Find on this page', hint: 'Ctrl+F', run: () => setFinding(true) },
      { id: 'present', label: 'Present', hint: 'F5', run: () => s().setPresenting(true) },
      { id: 'undo', label: 'Undo', hint: 'Ctrl+Z', run: () => s().undo() },
      { id: 'redo', label: 'Redo', hint: 'Ctrl+Y', run: () => s().redo() },
      { id: 'save', label: 'Save', hint: 'Ctrl+S', run: () => void s().saveProject() },
      { id: 'grid', label: 'Toggle snapping to the grid', hint: 'Ctrl+Shift+G', run: () => s().setGridSnap(!s().doc.gridSnap) },
      { id: 'page', label: 'Add a page', run: () => s().addPage() },
      {
        id: 'arrange',
        label: t('canvasTools.arrangeLayers'),
        run: () => {
          const r = s().flowLayout();
          s().sayOfDiagram(arrangeByLayerMessage(r));
          // Shown as the toolbar's button shows it: the page whole, a
          // selection only when it is no longer all in the window.
          const { width, height } = rfStore.getState();
          viewToResult(r, activePage(s().doc).nodes, rf, { width, height }, () => s().requestFit());
        },
      },
      { id: 'start', label: 'Start checks', run: () => void s().startValidation() },
      { id: 'stop', label: 'Stop validation', run: () => void s().stopValidation() },
      { id: 'help', label: 'Keyboard shortcuts', hint: '?', run: () => setHelp(true) },
      { id: 'contrast', label: t('palette.contrast'), run: () => s().setSettings({ highContrast: !s().settings.highContrast }) },
      tab('discover', 'Ping sweep'),
      tab('crawl', 'Discover devices'),
      tab('path', 'Path check'),
      // Where these live now: Racks and Inventory on the rail, Compare in
      // the dock's Monitor group, the two imports in the Import dialog.
      { id: 'tab-racks', label: 'Open Racks', hint: 'Rail', run: () => s().setToolsOpen(true, 'racks') },
      { id: 'tab-inventory', label: 'Open Inventory', hint: 'Rail', run: () => s().setToolsOpen(true, 'lifecycle') },
      { id: 'tab-compare', label: 'Open Compare runs', hint: 'Monitor', run: () => s().requestPanelTab('compare') },
      { id: 'tab-csv', label: 'Import from a file', hint: 'Import', run: () => s().setImportOpen('csv') },
      { id: 'tab-visio', label: 'Import from a drawing', hint: 'Import', run: () => s().setImportOpen('visio') },
      tab('events', 'Event timeline'),
    ];
  // eslint-disable-next-line react-hooks/preserve-manual-memoization -- reports only on React Compiler output; this app is not built with the compiler
  }, [fitEverything, zoomToSelection, rf, rfStore]);

  // Something asked for the page to be fitted — landing on a
  // generated application page showing one corner of it is a poor arrival.
  //
  // The fit runs when the *request number* changes, and nothing else.
  // `fitEverything` is rebuilt whenever `pg.nodes` changes identity, and a
  // selection does exactly that — so listing it here re-fitted the sheet on
  // every click on a device, throwing away wherever the person had put the
  // canvas. It is read through a ref so the effect always calls the current
  // one without depending on it.
  const fitEverythingRef = useRef(fitEverything);
  // eslint-disable-next-line react-hooks/refs -- latest-value ref, read only by listeners and callbacks after render
  fitEverythingRef.current = fitEverything;
  const fitRequest = useStore((s) => s.fitRequest);
  useEffect(() => {
    if (fitRequest === 0) return;
    // After the page has been laid out, or it fits the one before it.
    const timer = setTimeout(() => fitEverythingRef.current(), 60);
    return () => clearTimeout(timer);
  }, [fitRequest]);

  // What a result just added asked to be seen: selected and brought into
  // view once the page is drawn with it, read when the timer fires. Only what
  // Ctrl+A would select is: what a view, a layer or a filter keeps off the
  // canvas is not selected unseen, and where none of it can be, nothing is
  // selected and nothing moves. Only a request made while
  // the canvas is there: one from before is not answered when it is drawn
  // again.
  const showRequest = useStore((s) => s.showRequest);
  const showSeen = useRef(showRequest.seq);
  useEffect(() => {
    if (showRequest.seq === showSeen.current) return;
    showSeen.current = showRequest.seq;
    const timer = setTimeout(() => {
      if (showRequest.look) {
        const ids = new Set(showRequest.ids);
        const boxes = activePage(useStore.getState().doc).nodes.filter((n) => ids.has(n.id))
          .map((n) => ({ x: n.position.x, y: n.position.y, width: n.width ?? n.measured?.width ?? 76, height: n.height ?? n.measured?.height ?? 76 }));
        const { width, height } = rfStore.getState();
        // No closer than it was: only what is out of sight is brought in.
        if (leftTheView(boxes, shownPart(rf.getViewport(), { width, height }))) fitDrawn(0.2, { maxZoom: rf.getZoom(), ids, duration: 200 });
        return;
      }
      const fit = useStore.getState().selectShown(showRequest.ids, reachNow.current);
      if (fit === 'page') fitEverythingRef.current();
      else if (fit === 'selection') {
        const ids = new Set(activePage(useStore.getState().doc).nodes.filter((n) => n.selected).map((n) => n.id));
        fitDrawn(0.3, { maxZoom: 2, ids, duration: 200 });
      }
    }, 60);
    return () => clearTimeout(timer);
  }, [showRequest, fitDrawn, rf, rfStore]);

  // A result elsewhere asked to see one device on the diagram: zoom to it,
  // once its page is the one drawn. Read from the store when the timer
  // fires, so a page switched to by the same request is the one measured.
  const revealRequest = useStore((s) => s.revealRequest);
  useEffect(() => {
    if (!revealRequest) return;
    const timer = setTimeout(() => {
      const node = activePage(useStore.getState().doc).nodes.find((n) => n.id === revealRequest.nodeId);
      if (!node) return;
      const w = node.width ?? node.measured?.width ?? 76;
      const h = node.height ?? node.measured?.height ?? 76;
      // Close enough to read its ports, never further out than it was.
      void rf.setCenter(node.position.x + w / 2, node.position.y + h / 2, { zoom: Math.max(rf.getZoom(), 1.5), duration: 200 });
    }, 60);
    return () => clearTimeout(timer);
  }, [revealRequest, rf]);

  /** Remember where the viewport is, as "View N" on this page. */
  const saveViewpoint = useCallback(() => {
    const list = pg.canvas.viewpoints ?? [];
    const taken = new Set(list.map((v) => v.name));
    let n = list.length + 1;
    while (taken.has(`View ${n}`)) n += 1;
    const name = `View ${n}`;
    const { x, y, zoom } = rf.getViewport();
    useStore.getState().setCanvas({ viewpoints: [...list, { id: uid(), name, x, y, zoom }] });
    const place = list.length + 1;
    useStore.getState().setStatusMessage(
      place <= 9 ? `Saved ${name}. Alt+${place} comes back to it.` : `Saved ${name}. The canvas menu comes back to it.`,
    );
  }, [pg.canvas.viewpoints, rf]);

  const goToViewpoint = useCallback(
    (index: number) => {
      const v = (pg.canvas.viewpoints ?? [])[index];
      if (!v) return false;
      void rf.setViewport({ x: v.x, y: v.y, zoom: v.zoom }, { duration: 250 });
      return true;
    },
    [pg.canvas.viewpoints, rf],
  );

  // Space held is "grab the diagram". Kept separate from the shortcut handler
  // below because it has to watch both the press and the release, and must
  // not fire while someone is typing a device name.
  useEffect(() => {
    // How the focus last moved: Space presses a control the keyboard was
    // moved to, and is the hand over one that only kept the focus after a
    // click.
    const moves = focusMoves();
    /** What Space is where the keyboard is now. */
    const spaceNow = (e: KeyboardEvent): SpaceIs => {
      const now = useStore.getState();
      const el = e.target as HTMLElement | null;
      return spaceIs({ cover: diagramCover(el, now, document), presenting: now.presenting, target: el, focusedBy: moves.by() });
    };
    const typing = (t: EventTarget | null) => {
      const el = t as HTMLElement | null;
      return Boolean(
        el && (['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName) || el.isContentEditable),
      );
    };
    // Shift is the other hand, and the one people reach for first:
    // it used to draw React Flow's selection box, which a plain drag
    // on the pane already does, so nothing is lost by making it pan. Not while
    // Alt is down — Alt+Shift is the lasso that adds to a selection.
    const hand = (e: KeyboardEvent) =>
      e.code === 'Space' ||
      // Not with Ctrl or Cmd: Ctrl+Shift+[ and friends are shortcuts, and the
      // hand appearing under them for as long as the keys are down is noise.
      (e.key === 'Shift' && !e.altKey && !altDown.current && !e.ctrlKey && !e.metaKey);
    const down = (e: KeyboardEvent) => {
      if (e.key === 'Alt') {
        altDown.current = true;
        // Shift first and Alt second is a lasso that adds to the selection,
        // pressed in the other order; let go of the diagram and leave the
        // canvas to it, unless a pan is already under way.
        if (!panFrom.current) setPanning(false);
      }
      if (!hand(e) || e.repeat || typing(e.target)) return;
      // Space is the hand only where there is a diagram to grab and the
      // keyboard is not on something Space presses. Left alone otherwise:
      // taken here, no button, tab or menu item in an open project could
      // be pressed with it, and it did not turn the page while presenting.
      if (e.code === 'Space' && spaceNow(e) !== 'hand') return;
      // Space scrolls the page otherwise, which on a canvas means nothing
      // visible happens and the diagram jumps.
      e.preventDefault();
      setPanning(true);
      // The button went down a moment before space, as happens when
      // both are pressed together. React Flow has already begun a selection
      // box; stop it, drop whatever it caught, and pan from here instead.
      const held = pointerHeld.current;
      if (held && !panFrom.current) {
        rfStore.setState({ userSelectionActive: false, userSelectionRect: null, nodesSelectionActive: false });
        rfStore.getState().resetSelectedElements();
        grabAt(held.x, held.y);
      }
    };
    // React Flow listens on the window for Space too, as a hand of its own,
    // and marks the key taken unless it is on a button or a link: a menu
    // opened by its summary, and any other control that is neither, could
    // still not be pressed. The document hears a key before the window
    // does, so a Space that is a press, or nothing of the diagram's, stops
    // here, and reaches the browser as any key does on a page without a
    // diagram.
    const keepFromTheHand = (e: KeyboardEvent) => {
      if (e.code !== 'Space' || typing(e.target)) return;
      const is = spaceNow(e);
      if (is === 'press' || is === 'unused') e.stopPropagation();
    };
    const up = (e: KeyboardEvent) => {
      if (e.key === 'Alt') altDown.current = false;
      if (e.code !== 'Space' && e.key !== 'Shift') return;
      // A drag already under way keeps going until the *button* is released.
      // Space starts the hand; letting go of it half way through a
      // drag is what everyone does, and tearing the hand away there left the
      // diagram sliding to a stop under the cursor instead of following it.
      if (panFrom.current) {
        releaseAfterDrag.current = true;
        return;
      }
      setPanning(false);
    };
    // Releasing space while the window is not focused would otherwise leave
    // the canvas stuck in panning.
    const blur = () => {
      altDown.current = false;
      panFrom.current = null;
      releaseAfterDrag.current = false;
      setPanning(false);
    };
    // Where a held button is now, so a pan that starts mid-drag starts from
    // the pointer rather than from where the button first went down.
    const track = (e: PointerEvent) => {
      if (pointerHeld.current) pointerHeld.current = { x: e.clientX, y: e.clientY };
    };
    const release = () => {
      pointerHeld.current = null;
    };
    // Ahead of anything that might stop them on the way: what is wanted is
    // every key, every press and every move of the focus.
    window.addEventListener('keydown', moves.key, true);
    window.addEventListener('pointerdown', moves.pointer, true);
    window.addEventListener('focusin', moves.focused, true);
    document.addEventListener('keydown', keepFromTheHand);
    window.addEventListener('keydown', down);
    window.addEventListener('keyup', up);
    window.addEventListener('blur', blur);
    window.addEventListener('pointermove', track);
    window.addEventListener('pointerup', release);
    window.addEventListener('pointercancel', release);
    return () => {
      window.removeEventListener('keydown', moves.key, true);
      window.removeEventListener('pointerdown', moves.pointer, true);
      window.removeEventListener('focusin', moves.focused, true);
      document.removeEventListener('keydown', keepFromTheHand);
      window.removeEventListener('pointercancel', release);
      window.removeEventListener('keydown', down);
      window.removeEventListener('keyup', up);
      window.removeEventListener('blur', blur);
      window.removeEventListener('pointermove', track);
      window.removeEventListener('pointerup', release);
    };
  }, [grabAt, rf, rfStore]);

  // In zoom mode, Shift+wheel scrolls the sheet — the wheel's one
  // other job — ahead of React Flow's own listener, which would zoom.
  const wheelMode = useStore((s) => s.settings.wheel);
  useEffect(() => {
    if (wheelMode !== 'zoom') return;
    // On the canvas wrapper, in the capture phase: React Flow's own wheel
    // listener is on the pane inside it, a listener on the same element
    // could not get ahead of it, and while Shift is held the pan sheet
    // lies over the pane and would take the event first.
    const pane = document.querySelector<HTMLElement>('.cv-canvas');
    if (!pane) return;
    const onWheel = (e: WheelEvent) => {
      if (!e.shiftKey || e.ctrlKey || e.metaKey) return;
      e.preventDefault();
      e.stopPropagation();
      const v = rf.getViewport();
      // A mouse gives the whole scroll as deltaY; Shift turns it sideways
      // when nothing else is sideways, the way a document scrolls.
      const dx = e.deltaX !== 0 ? e.deltaX : e.deltaY;
      const dy = e.deltaX !== 0 ? e.deltaY : 0;
      void rf.setViewport({ x: v.x - dx, y: v.y - dy, zoom: v.zoom });
    };
    pane.addEventListener('wheel', onWheel, { capture: true, passive: false });
    return () => pane.removeEventListener('wheel', onWheel, { capture: true });
  }, [wheelMode, rf]);

  // A pinch on a Mac's trackpad. Chromium reports one as a wheel with Ctrl
  // held, which React Flow reads. WebKit reports `gesturestart` and
  // `gesturechange`, each carrying how far the fingers have spread since the
  // pinch began, and nothing read those: a pinch did nothing. The zoom is
  // the one the pinch began at times that spread, about the pointer.
  useEffect(() => {
    const pane = document.querySelector<HTMLElement>('.cv-canvas');
    if (!pane) return;
    let began = 1;
    const start = (e: Event) => {
      e.preventDefault();
      began = rf.getViewport().zoom;
    };
    const change = (e: Event) => {
      e.preventDefault();
      const g = e as Event & { scale?: number; clientX?: number; clientY?: number };
      if (typeof g.scale !== 'number' || !Number.isFinite(g.scale) || g.scale <= 0) return;
      const v = rf.getViewport();
      const zoom = Math.min(100, Math.max(0.01, began * g.scale));
      const box = pane.getBoundingClientRect();
      const px = (g.clientX ?? box.left + box.width / 2) - box.left;
      const py = (g.clientY ?? box.top + box.height / 2) - box.top;
      void rf.setViewport({ x: px - (px - v.x) * (zoom / v.zoom), y: py - (py - v.y) * (zoom / v.zoom), zoom });
    };
    pane.addEventListener('gesturestart', start, { passive: false });
    pane.addEventListener('gesturechange', change, { passive: false });
    return () => {
      pane.removeEventListener('gesturestart', start);
      pane.removeEventListener('gesturechange', change);
    };
  }, [rf]);

  // Presenting shows the page: fitted to the screen on the way in, as the
  // canvas takes the room the chrome gave up and then the whole screen, and
  // again on each page turned to; then the view the person had is put back
  // (usePageViews).
  // A view moved by hand while presenting is left alone until F fits it.
  const presentFitted = useRef(true);
  useEffect(() => {
    if (!presenting) return;
    presentFitted.current = true;
    let timer = 0;
    const fit = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        if (presentFitted.current) fitEverythingRef.current();
      }, 60);
    };
    fit();
    const sized = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(fit);
    if (wrapper.current) sized?.observe(wrapper.current);
    return () => {
      window.clearTimeout(timer);
      sized?.disconnect();
    };
  }, [presenting]);
  // A menu is of the mode it was opened in: left by the system's own means
  // (Escape in WebKit, which the page is not told of) the presentation's
  // stood open over the diagram, offering to stop what had stopped.
  useEffect(() => useStore.subscribe((s, was) => { if (s.presenting !== was.presenting) setMenu(null); }), []);
  useEffect(() => {
    if (!presenting) return;
    presentFitted.current = true;
    const timer = window.setTimeout(() => fitEverythingRef.current(), 60);
    return () => window.clearTimeout(timer);
  }, [presenting, doc.activePageId]);

  // Printing at 1:1 — the sheet's corner at the paper's, one unit
  // to 1/144 inch — for the length of the print job, then back.
  const printScale = useStore((s) => s.settings.printScale);
  const printingNow = useStore((s) => s.printing);
  useEffect(() => {
    if (!printingNow || printScale !== 'actual') return;
    const was = rf.getViewport();
    const sheet = effectivePage(pg.canvas.sheetRect, pg.nodes);
    void rf.setViewport({ x: -sheet.x * PRINT_ACTUAL_ZOOM, y: -sheet.y * PRINT_ACTUAL_ZOOM, zoom: PRINT_ACTUAL_ZOOM });
    return () => { void rf.setViewport(was); };
    // The sheet at the moment printing starts is the one that goes on paper.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [printingNow, printScale, rf]);

  // Keyboard shortcuts. Ignored while typing in a field, and the diagram's
  // own only while the diagram is what is in use.
  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      // Taken already: the arrows moving between a table's rows, say,
      // which must not also nudge the device that row selected. One key
      // is heard all the same: React Flow marks Space taken for its own
      // hand before this is reached, and while presenting Space is the
      // next page.
      const nextPage =
        e.code === 'Space' &&
        spaceIs({ cover: diagramCover(el, useStore.getState(), document), presenting, target: el, focusedBy: 'pointer' }) === 'page';
      if (e.defaultPrevented && !nextPage) return;
      if (el && ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName)) return;
      const mod = e.ctrlKey || e.metaKey;
      // This listener is the window's, and the canvas stays mounted, with
      // its selection, behind the Addresses, Racks, Inventory and guide
      // screens: Delete pressed there removed what was selected on a
      // diagram nobody could see, and autosave kept it. From another
      // screen, and with a menu or a dialog open over the diagram, only
      // what is the project's is heard: save, undo and redo.
      const now = useStore.getState();
      const { elsewhere, over } = diagramCover(el, now, document);
      if (elsewhere || over) {
        const key = e.key.toLowerCase();
        if (mod && key === 's') {
          e.preventDefault();
          void now.saveProject();
        } else if (elsewhere && !over && mod && key === 'z' && !e.shiftKey) {
          e.preventDefault();
          now.undo();
        } else if (elsewhere && !over && mod && (key === 'y' || (e.shiftKey && key === 'z'))) {
          e.preventDefault();
          now.redo();
        } else if (help && (e.key === 'Escape' || e.key === '?')) {
          // The list of shortcuts is this canvas's own, and is closed by
          // the keys that open and close it.
          e.preventDefault();
          setHelp(false);
        }
        return;
      }
      // In presentation the keys are for moving between pages, fitting the
      // page and leaving; nothing edits the diagram. Ahead of every key
      // that does: the arranging keys used to be heard first.
      if (presenting) {
        const pages = doc.pages;
        const at = pages.findIndex((p) => p.id === doc.activePageId);
        if (e.key === 'Escape' || e.key === 'F5') {
          e.preventDefault();
          useStore.getState().setPresenting(false);
        } else if (['PageDown', 'ArrowRight', 'ArrowDown', ' '].includes(e.key)) {
          e.preventDefault();
          const next = pages[Math.min(pages.length - 1, Math.max(0, at) + 1)];
          if (next) useStore.getState().setActivePage(next.id);
        } else if (['PageUp', 'ArrowLeft', 'ArrowUp'].includes(e.key)) {
          e.preventDefault();
          const prev = pages[Math.max(0, at - 1)];
          if (prev) useStore.getState().setActivePage(prev.id);
        } else if ((e.key === 'f' || e.key === 'F') && !mod && !e.altKey) {
          // Taken, so the key is the page's alone wherever it is heard.
          e.preventDefault();
          presentFitted.current = true;
          fitEverything();
        }
        return;
      }
      // Ctrl+Alt+letter arranges a multiple selection — the keyboard half of
      // the context menu's align and distribute.
      if (mod && e.altKey) {
        const how = ({
          l: 'left', c: 'centre', r: 'right',
          t: 'top', m: 'middle', b: 'bottom',
          h: 'across', v: 'down',
        } as const)[e.key.toLowerCase() as 'l'];
        if (how) {
          if (pg.nodes.filter((n) => n.selected).length > 1) {
            e.preventDefault();
            arrangeSelection(how);
            return;
          }
        }
      }
      if (e.key === 'F5') {
        e.preventDefault();
        useStore.getState().setPresenting(true);
        return;
      }
      // Ctrl+PageUp/PageDown steps through the pages.
      if (mod && (e.key === 'PageDown' || e.key === 'PageUp')) {
        e.preventDefault();
        const pages = doc.pages;
        const at = Math.max(0, pages.findIndex((p) => p.id === doc.activePageId));
        const to = pages[Math.min(pages.length - 1, Math.max(0, at + (e.key === 'PageDown' ? 1 : -1)))];
        if (to) useStore.getState().setActivePage(to.id);
        return;
      }
      // Alt+1…9 goes back to a saved view on this page.
      if (e.altKey && !mod && /^Digit[1-9]$/.test(e.code)) {
        if (goToViewpoint(Number(e.code.slice(5)) - 1)) e.preventDefault();
        return;
      }
      // With Shift these size the interface instead (App).
      if (mod && !e.altKey && !e.shiftKey && (e.key === '=' || e.key === '+')) {
        // Ctrl+= in, Ctrl+− out, Ctrl+0 actual size.
        e.preventDefault();
        void rf.zoomIn({ duration: 120 });
      } else if (mod && !e.altKey && !e.shiftKey && (e.key === '-' || e.key === '_')) {
        e.preventDefault();
        void rf.zoomOut({ duration: 120 });
      } else if (mod && !e.altKey && !e.shiftKey && e.key === '0') {
        e.preventDefault();
        void rf.zoomTo(1, { duration: 150 });
      } else if (mod && e.key.toLowerCase() === 'a') {
        e.preventDefault();
        // Everything on show, with what is folded away behind it, and not
        // what a view or a filter has taken off the page.
        useStore.getState().selectAll(reachNow.current);
        useStore.getState().sayFolded('fold.selected');
      } else if (mod && e.key.toLowerCase() === 'c') {
        // Text selected to be copied is what Ctrl+C is for: an answer in
        // the chat, a cell of a table. The browser copies it.
        const text = window.getSelection();
        if (text && !text.isCollapsed && text.toString().trim() !== '') return;
        const copied = useStore.getState().copySelection();
        if (copied > 0) {
          e.preventDefault();
          if (!useStore.getState().sayFolded('fold.copied')) useStore.getState().sayOfDiagram(`Copied ${t('plural.object', { count: copied })}.`);
        }
      } else if (mod && e.shiftKey && e.key.toLowerCase() === 'v') {
        e.preventDefault();
        const pasted = useStore.getState().pasteInPlace();
        useStore.getState().setStatusMessage(
          pasted > 0 ? `Pasted ${t('plural.object', { count: pasted })} where they were copied from.` : 'Nothing has been copied.',
        );
      } else if (mod && e.key.toLowerCase() === 'v') {
        const pasted = useStore.getState().paste();
        if (pasted > 0) {
          e.preventDefault();
          useStore.getState().setStatusMessage(`Pasted ${t('plural.object', { count: pasted })}.`);
        }
      } else if (mod && e.shiftKey && e.key.toLowerCase() === 'g') {
        e.preventDefault();
        const on = !doc.gridSnap;
        useStore.getState().setGridSnap(on);
        useStore.getState().setStatusMessage(on ? 'Snapping to the grid.' : 'Not snapping to the grid.');
      } else if (mod && (e.code === 'BracketRight' || e.code === 'BracketLeft')) {
        // Ctrl+] / Ctrl+[ a step, with Shift all the way.
        e.preventDefault();
        const up = e.code === 'BracketRight';
        reorder(null, e.shiftKey ? (up ? 'front' : 'back') : up ? 'forward' : 'backward');
      } else if (mod && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setPalette(true);
      } else if (mod && e.key.toLowerCase() === 'f') {
        e.preventDefault();
        setFinding(true);
      } else if (mod && e.key.toLowerCase() === 's') {
        e.preventDefault();
        void useStore.getState().saveProject();
      } else if (mod && e.key.toLowerCase() === 'z' && !e.shiftKey) {
        e.preventDefault();
        useStore.getState().undo();
      } else if (mod && (e.key.toLowerCase() === 'y' || (e.shiftKey && e.key.toLowerCase() === 'z'))) {
        e.preventDefault();
        useStore.getState().redo();
      } else if (mod && e.key.toLowerCase() === 'd') {
        e.preventDefault();
        // Everything selected and the links between them, one grid step
        // over; the copies take the selection, and the originals let go of
        // it, or the next Delete removes both.
        useStore.getState().duplicate();
      } else if (e.key.startsWith('Arrow') && e.altKey && !mod) {
        // Alt+arrow goes to the nearest device that way; with nothing
        // selected, to the device nearest the middle of the view.
        e.preventDefault();
        // Of what is drawn: not to a device behind a chip, and to a folded
        // site as its box.
        const drawn = drawnNow.current;
        const boxes = viewedNow.current
          .filter((n) => drawn.has(n.id) && (n.type === 'note' || (n.data as DeviceNodeData).deviceType !== 'zone'))
          .map((n) => ({ id: n.id, x: n.position.x, y: n.position.y, w: n.width ?? n.measured?.width ?? 76, h: n.height ?? n.measured?.height ?? 76 }));
        const { holderOf } = foldsNow(useStore.getState());
        const from = new Set(pg.nodes.filter((n) => n.selected).map((n) => (drawn.has(n.id) ? n.id : (holderOf.get(n.id) ?? n.id))));
        const wrap = document.querySelector('.cv-canvas')?.getBoundingClientRect();
        const middle = rf.screenToFlowPosition({ x: (wrap?.left ?? 0) + (wrap?.width ?? 800) / 2, y: (wrap?.top ?? 0) + (wrap?.height ?? 600) / 2 });
        const dir = e.key.slice(5).toLowerCase() as Direction;
        const target = from.size === 1 ? nearestInDirection(boxes, [...from][0]!, dir) : nearestTo(boxes, middle.x, middle.y);
        if (!target) return;
        const to = viewedNow.current.find((n) => n.id === target);
        selectAlone(target);
        if (to?.type === 'note') useStore.getState().select(null, null);
        const b = boxes.find((x) => x.id === target)!;
        const { x: vx, y: vy, zoom } = rf.getViewport();
        const sx = b.x * zoom + vx;
        const sy = b.y * zoom + vy;
        if (wrap && (sx < 40 || sy < 40 || sx + b.w * zoom > wrap.width - 40 || sy + b.h * zoom > wrap.height - 40)) {
          void rf.setCenter(b.x + b.w / 2, b.y + b.h / 2, { zoom, duration: 200 });
        }
        // Announced for a screen reader through the live status line.
        const d = to?.data as DeviceNodeData | undefined;
        useStore.getState().sayOfDiagram(`${d?.label ?? 'Note'} selected`, 'selection');
      } else if (e.key.startsWith('Arrow') && !mod) {
        // Arrows nudge by a pixel, Shift-arrows by a grid step. The keyboard
        // is how the last two pixels of a layout actually get done.
        const ids = pg.nodes
          .filter((n) => n.selected && !(n.data as { locked?: boolean }).locked)
          .map((n) => n.id);
        if (ids.length > 0) {
          e.preventDefault();
          const step = e.shiftKey ? 60 : 1;
          const dx = e.key === 'ArrowLeft' ? -step : e.key === 'ArrowRight' ? step : 0;
          const dy = e.key === 'ArrowUp' ? -step : e.key === 'ArrowDown' ? step : 0;
          // One step to undo for one run of the arrows, whatever it carries.
          useStore.getState().commitEdit(`nudge:${ids.join(',')}`);
          useStore.getState().onNodesChange(
            pg.nodes
              .filter((n) => ids.includes(n.id))
              .map((n) => ({
                id: n.id,
                type: 'position' as const,
                position: { x: n.position.x + dx, y: n.position.y + dy },
              })),
          );
        }
      } else if (e.key === 'Escape') {
        // Layered: the first Escape closes what is on top, the next clears
        // the selection. One key, nearest thing first.
        if (help) {
          setHelp(false);
          return;
        }
        if (useStore.getState().focus) {
          useStore.getState().setFocus(null);
          return;
        }
        useStore.getState().selectNone();
        useDragOverlay.getState().showGuides([]);
      } else if (e.key === '?') {
        e.preventDefault();
        setHelp((h) => !h);
      } else if (e.key === 'Delete' || e.key === 'Backspace') {
        e.preventDefault();
        useStore.getState().deleteSelected();
      } else if (e.key === 'F' && e.shiftKey && !mod) {
        zoomToSelection();
      } else if (e.key === 'f' && !mod) {
        fitEverything();
      }
    };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [pg.nodes, rf, fitEverything, help, zoomToSelection, goToViewpoint, reorder, doc.activePageId, doc.gridSnap, doc.pages, presenting, selectAlone]);

  // What the page's shape says, worked out from the document: what is
  // looked at, lit, folded and drawn. A drag changes none of it, and the
  // canvas does not render while one is in flight; CanvasFlow draws the
  // devices where the drag has them.
  const printing = useStore((s) => s.printing);
  const viewed = useMemo(
    () => pageView(pg.nodes, pg.edges, { layers: pg.canvas.layers, hideManagement: pg.canvas.hideManagement, hideLogical: pg.canvas.hideLogical }, folded, printing),
    [pg.nodes, pg.edges, pg.canvas.layers, pg.canvas.hideManagement, pg.canvas.hideLogical, folded, printing],
  );
  // Its links as the one list while they are the same links: with a view
  // hidden or a site folded the list is made again for every device
  // selected or moved, and nothing that reads the links need run for that.
  const viewedEdges = useSteady(viewed.edges, sameItems);
  const view = useMemo(() => (viewedEdges === viewed.edges ? viewed : { nodes: viewed.nodes, edges: viewedEdges }), [viewed, viewedEdges]);
  // eslint-disable-next-line react-hooks/refs -- latest-value ref, read only by listeners and callbacks after render
  viewedNow.current = view.nodes;

  // What the filter or focus leaves lit. Status is only
  // listened to when the filter asks about it.
  const canvasFilter = useStore((s) => s.canvasFilter);
  const focus = useStore((s) => s.focus);
  const statusTick = useStore((s) => (s.canvasFilter?.status ? s.runtime : null));
  const lit = useMemo(
    () => litNodes(view.nodes, view.edges, canvasFilter, focus, (id) => useStore.getState().nodeStatus(id)),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [view.nodes, view.edges, canvasFilter, focus, statusTick],
  );
  // With *Hide what does not match* ticked, the same match takes the
  // rest off the page instead of fading it. Nothing is deleted — `view.nodes`
  // is the drawing, not the document — and clearing the filter brings it all
  // back. A section (zone) always matches, so the backdrop never vanishes from
  // under the devices standing on it.
  const hiding = hidingUnmatched(canvasFilter) && lit !== null;
  // And whatever is folded away behind a collapsed device. The two
  // are independent — a device can be filtered out, folded away, or both —
  // so they are one set of ids to leave out of the drawing.
  const manualCollapsed = useStore((s) => s.collapsed);
  const autoCollapsed = useStore((s) => s.autoCollapsed);
  // What is behind which chip, worked out once here and read by the store
  // for the edits that follow (lib/folds.ts).
  const folds = useMemo(() => {
    const now = { collapsed: manualCollapsed, autoCollapsed, foldedGroups, printing };
    return keepFolds(pg, now, foldsOfView(view, openPage(pg.nodes, pg.edges, pg.canvas, printing), now));
    // eslint-disable-next-line react-hooks/exhaustive-deps -- of the canvas only its views, which `view` follows
  }, [view, pg.nodes, pg.edges, pg.canvas.layers, pg.canvas.hideManagement, pg.canvas.hideLogical, manualCollapsed, autoCollapsed, foldedGroups, printing]);
  // What of it a filter that hides leaves, with every folded site open: a
  // site's box is asked for each device in it, not for the box.
  const litOpen = useMemo(
    () => (hiding && foldedGroups.length > 0 ? litNodes(folds.open.nodes, folds.open.edges, canvasFilter, focus, (id) => useStore.getState().nodeStatus(id)) : lit),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [hiding, foldedGroups, lit, folds.open, canvasFilter, focus, statusTick],
  );
  const folder = folds.folder;
  const collapsed = useSteady(folds.holders, sameItems);
  const foldedBranches = folds.hidden.size > 0 ? folds.hidden : null;
  const shownNodes = useMemo(
    () =>
      view.nodes.filter(
        (n) => !(hiding && lit && !lit.has(n.id)) && !(foldedBranches && foldedBranches.has(n.id)),
      ),
    [view.nodes, hiding, lit, foldedBranches],
  );

  const foldFans = settings.foldFans;
  const drill = useStore((s) => s.drill);
  // What the fans are depends on the links, not on where anything is, so
  // the holders are read again only when the page's shape changes.
  const structure = useMemo(
    () => `${pg.nodes.map((n) => n.id).join('\u0000')}|${pg.edges.map((e) => `${e.source}>${e.target}`).join('\u0000')}`,
    [pg.nodes, pg.edges],
  );

  // The chips: one under each device holding a folded fan, one under each
  // folded site's box. Worked out from the devices where the document has
  // them; a chip follows a device being dragged by reading the drag
  // overlay. The list already drawn is kept while it says the same thing,
  // so the chips are not drawn again for nothing.
  const chipsShown = useRef<ChipSpec[] | null>(null);
  const chips = useMemo<ChipSpec[]>(() => {
    if (presenting || printing) return [];
    const byId = new Map(pg.nodes.map((n) => [n.id, n]));
    const shownById = new Map(shownNodes.map((n) => [n.id, n]));
    const out: ChipSpec[] = [];
    for (const id of collapsed) {
      const node = shownById.get(id);
      if (!node) continue;
      // Whatever the fold hides, a shape or a note too, so that nothing
      // leaves the page without a chip to bring it back. Of what a filter
      // hides the chip says nothing: opened, it is not there.
      const held = (folds.behind.get(id) ?? [])
        .filter((h) => !(hiding && litOpen) || litOpen.has(h))
        .map((h) => byId.get(h))
        .filter((n): n is TopoNode => n !== undefined);
      if (held.length > 0) out.push({ id, kind: 'branch', node, held });
    }
    for (const node of shownNodes) {
      if (!isCollapsed(node.id)) continue;
      const held = (folds.behind.get(node.id) ?? []).map((h) => byId.get(h)).filter((n): n is TopoNode => n !== undefined);
      out.push({ id: node.id, kind: 'site', node, held, label: (node.data as DeviceNodeData).label });
    }
    /* eslint-disable react-hooks/refs -- keeps the previous result so its identity stays stable across renders */
    chipsShown.current = keepChips(chipsShown.current, out);
    return chipsShown.current;
    /* eslint-enable react-hooks/refs */
  }, [collapsed, shownNodes, folds, pg.nodes, hiding, litOpen, presenting, printing]);
  /** Brings the view to a set of devices, by where the document has them
   *  — folded or not, so a chip's fan is framed where it will open. */
  const fitTo = useCallback(
    (ids: Iterable<string>) => {
      const want = new Set(ids);
      const boxes = activePage(useStore.getState().doc).nodes.filter((n) => want.has(n.id));
      if (boxes.length === 0) return;
      const x1 = Math.min(...boxes.map((n) => n.position.x));
      const y1 = Math.min(...boxes.map((n) => n.position.y));
      const x2 = Math.max(...boxes.map((n) => n.position.x + (n.width ?? n.measured?.width ?? 76)));
      const y2 = Math.max(...boxes.map((n) => n.position.y + (n.height ?? n.measured?.height ?? 76)));
      rf.fitBounds({ x: x1, y: y1, width: x2 - x1, height: y2 - y1 }, { padding: 0.3, duration: 250 });
    },
    [rf],
  );
  /** A chip opened: the fan or site comes back, the view goes to it, and
   *  the breadcrumb remembers the way in. */
  const openChip = useCallback(
    (chip: ChipSpec) => {
      const s = useStore.getState();
      if (chip.kind === 'site') {
        setFolded((was) => {
          const next = new Set(was);
          next.delete(groupIdOf(chip.id));
          return next;
        });
      } else {
        setBranchFolded(chip.id, false);
      }
      s.setDrill([...s.drill.filter((d) => d !== chip.id), chip.id]);
      fitTo([...(chip.kind === 'site' ? [] : [chip.id]), ...chip.held.map((n) => n.id)]);
    },
    [fitTo, setBranchFolded, setFolded],
  );
  // A diagnosis on the map: the zoom's folds over a hop it is about are
  // opened, as a chip opened by hand would be; a hop behind a fold made by
  // hand is drawn on that fold's chip, with a button to open it.
  const diagnosis = useStore((s) => s.diagnosis);
  const diagnosedIds = useMemo(() => {
    if (!diagnosis) return null;
    const r = diagnosis.report;
    return r.path ? pathOverlay(pg, r).nodeIds : findingMarks(r, pg).nodeIds;
  }, [diagnosis, pg]);
  const diagFolds = useMemo(
    () => (diagnosedIds ? foldsFor(diagnosedIds, pg.nodes, pg.edges, { manual: manualCollapsed, auto: autoCollapsed, folded }) : null),
    [diagnosedIds, pg.nodes, pg.edges, manualCollapsed, autoCollapsed, folded],
  );
  useEffect(() => {
    if (!diagFolds || diagFolds.open.length === 0) return;
    const s = useStore.getState();
    const open = new Set(diagFolds.open);
    s.setDrill([...s.drill.filter((d) => !open.has(d)), ...diagFolds.open]);
    s.setAutoCollapsed(s.autoCollapsed.filter((id) => !open.has(id)));
  }, [diagFolds]);
  const diagOnChip = diagFolds?.onChip ?? NO_CHIPS;
  // A diagnosis is drawn over the elements, from where React Flow has
  // them: while one is on the map the page is not drawn far.
  // And not when the person has switched the overview off.
  const farOff = diagnosis !== null || !settings.farView;
  const chipsNow = useRef(chips);
  // eslint-disable-next-line react-hooks/refs -- latest-value ref, read only by listeners and callbacks after render
  chipsNow.current = chips;
  const openFold = useCallback(
    (chipId: string) => {
      const chip = chipsNow.current.find((c) => c.id === chipId);
      if (chip) openChip(chip);
    },
    [openChip],
  );
  // Asked to fit: to what the diagnosis is about on this page, once the
  // page it opened on has been laid out.
  const diagFit = diagnosis?.fit ?? 0;
  const diagnosedNow = useRef(diagnosedIds);
  // eslint-disable-next-line react-hooks/refs -- latest-value ref, read only by listeners and callbacks after render
  diagnosedNow.current = diagnosedIds;
  useEffect(() => {
    if (diagFit === 0) return;
    const timer = setTimeout(() => {
      const ids = diagnosedNow.current;
      if (!ids || ids.length === 0) return;
      // Into the part of the canvas the report's panel does not cover, so
      // the path is not drawn under the panel that asked for it.
      const want = new Set(ids);
      const boxes = activePage(useStore.getState().doc).nodes.filter((n) => want.has(n.id));
      const area = wrapper.current?.getBoundingClientRect();
      const panel = document.querySelector('.cv-diagnose')?.getBoundingClientRect();
      if (boxes.length === 0 || !area) return;
      const x1 = Math.min(...boxes.map((n) => n.position.x));
      const y1 = Math.min(...boxes.map((n) => n.position.y));
      const x2 = Math.max(...boxes.map((n) => n.position.x + (n.width ?? n.measured?.width ?? 76)));
      const y2 = Math.max(...boxes.map((n) => n.position.y + (n.height ?? n.measured?.height ?? 76)));
      const covered = panel && panel.left <= area.left + 40 && panel.right > area.left ? Math.min(panel.right - area.left + 16, area.width * 0.6) : 0;
      const free = { w: area.width - covered, h: area.height };
      const pad = 0.3;
      const w = Math.max(1, x2 - x1);
      const h = Math.max(1, y2 - y1);
      const zoom = Math.min(free.w / (w * (1 + pad)), free.h / (h * (1 + pad)), 2);
      const x = covered + (free.w - w * zoom) / 2 - x1 * zoom;
      const y = (free.h - h * zoom) / 2 - y1 * zoom;
      void rf.setViewport({ x, y, zoom }, { duration: 250 });
    }, 80);
    return () => clearTimeout(timer);
  }, [diagFit, rf]);
  // The fans as this render folds them, for the breadcrumb's handler, which
  // is made once.
  const folderNow = useRef(folder);
  useLayoutEffect(() => {
    folderNow.current = folder;
  });
  /** A crumb clicked: everything opened after it folds again, and the view
   *  goes back to that level. */
  const backTo = useCallback(
    (index: number) => {
      const s = useStore.getState();
      for (const id of s.drill.slice(index + 1)) {
        if (isCollapsed(id)) setFolded((was) => new Set(was).add(groupIdOf(id)));
        else setBranchFolded(id, true);
      }
      s.setDrill(s.drill.slice(0, index + 1));
      const target = s.drill[index];
      if (target === undefined) fitDrawn(0.1, { duration: 250 });
      else if (!isCollapsed(target)) fitTo([target, ...folderNow.current(target)]);
    },
    [fitDrawn, fitTo, setFolded, setBranchFolded],
  );
  /** Everything folded opens again, and the view takes in the page. */
  const expandAll = useCallback(() => {
    useStore.getState().expandAll();
    fitDrawn(0.1, { duration: 250 });
  }, [fitDrawn]);
  const trail = useMemo<Crumb[]>(
    () =>
      drill.map((id) => ({ id, label: crumbLabel(id, pg.nodes) })),
    [drill, pg.nodes],
  );
  const hiddenDevices = useMemo(
    () => pg.nodes.filter(isDevice).length - shownNodes.filter((n) => isDevice(n) && !isCollapsed(n.id)).length,
    [pg.nodes, shownNodes],
  );
  // Each object's name, for a link's spoken label.
  // The same map while the names are the same: a click that selects a
  // device gives the page a new list of devices and changes no name, and a
  // new map here had every link's spoken label made again and React Flow
  // handed every link anew.
  const names = useSteady(useMemo(() => {
    const unnamed = t('canvas.linkEndNote');
    return new Map(view.nodes.map((n) => [n.id, (n.data as { label?: string; title?: string }).label ?? (n.data as { title?: string }).title ?? unnamed]));
  }, [view.nodes]), sameMap);

  // What is off the page is not selected. A device taken off it while
  // selected (its view hidden, a filter that hides what does not match)
  // kept its mark, which React Flow never clears for a
  // node it is no longer given: the next Delete, nudge, copy or align took
  // it too, unseen. The marks are let go as the drawing changes. What is
  // folded away behind a chip is on the page: it stays selected, so that
  // what is done to a selection does not depend on the zoom, and its chip
  // shows it.
  const drawn = useSteady(useMemo<ReadonlySet<string>>(() => new Set(shownNodes.map((n) => n.id)), [shownNodes]), sameSet);
  const reach = useSteady(useMemo(() => withinReach(drawn, folds, hiding ? litOpen : null), [drawn, folds, hiding, litOpen]), sameSet);
  useLayoutEffect(() => {
    /* eslint-disable react-hooks/immutability -- latest-value refs, read by the listeners an earlier effect puts on */
    drawnNow.current = drawn;
    reachNow.current = reach;
    /* eslint-enable react-hooks/immutability */
  }, [drawn, reach]);
  const reachEdges = folds.open.edges;
  useEffect(() => {
    const st = useStore.getState();
    const page = activePage(st.doc);
    const drawnNodes = reach;
    // A link with an end that is not there has nowhere to land.
    const drawnEdges = new Set(reachEdges.filter((e) => reach.has(e.source) && reach.has(e.target)).map((e) => e.id));
    const nodesGone = page.nodes.filter((n) => n.selected && !drawnNodes.has(n.id));
    const edgesGone = page.edges.filter((e) => e.selected && !drawnEdges.has(e.id));
    if (nodesGone.length) st.onNodesChange(nodesGone.map((n) => ({ type: 'select' as const, id: n.id, selected: false })));
    if (edgesGone.length) st.onEdgesChange(edgesGone.map((e) => ({ type: 'select' as const, id: e.id, selected: false })));
    // And the one the inspector shows, if it is of this page and off it.
    const named = useStore.getState();
    const nodeOff = named.selectedNodeId !== null && page.nodes.some((n) => n.id === named.selectedNodeId) && !drawnNodes.has(named.selectedNodeId);
    const edgeOff = named.selectedEdgeId !== null && page.edges.some((e) => e.id === named.selectedEdgeId) && !drawnEdges.has(named.selectedEdgeId);
    if (nodeOff || edgeOff) named.select(nodeOff ? null : named.selectedNodeId, edgeOff ? null : named.selectedEdgeId);
  }, [reach, reachEdges]);

  const flowStructure = useMemo<CanvasStructure>(
    () => ({ view, shown: shownNodes, drawn, reach, lit, hiding, collapsed, folder, names }),
    [view, shownNodes, drawn, reach, lit, hiding, collapsed, folder, names],
  );

  /* The menus are built from this render's state; the handlers that open
     them are made once and reach the latest builders through this. */
  /** What a right-click offers while presenting: the same wherever it
   *  lands, and nothing that changes the page. */
  const presentMenu = (): MenuItem[] => {
    const at = Math.max(0, doc.pages.findIndex((p) => p.id === doc.activePageId));
    const turn = (to: number) => () => {
      const page = doc.pages[to];
      if (page) useStore.getState().setActivePage(page.id);
    };
    return [
      {
        label: t('present.fit'),
        onSelect: () => {
          presentFitted.current = true;
          fitEverything();
        },
      },
      { label: t('present.next'), disabled: at >= doc.pages.length - 1, onSelect: turn(at + 1) },
      { label: t('present.previous'), disabled: at <= 0, onSelect: turn(at - 1) },
      { label: t('present.stop'), onSelect: () => useStore.getState().setPresenting(false) },
    ];
  };
  const menus = useRef({ nodeMenu, edgeMenu, paneMenu, presentMenu });
  useLayoutEffect(() => {
    menus.current = { nodeMenu, edgeMenu, paneMenu, presentMenu };
  });

  // While presenting the diagram is shown, not worked on. Every press on it
  // is taken here, at the window, ahead of whatever is under the pointer: a
  // device that would be dragged, a ring a link would be drawn from, a name
  // that would be typed into, the canvas's own menus. A press moves the
  // view, the wheel still zooms it, and a right-click offers what
  // presenting has. Pointing still shows what pointing shows.
  //
  // Following a link is looking at the page too: the link kept on a device
  // or a note, one written in a note's text, and the credit in the corner
  // still open at a click. A click, not the end of a drag: a press that
  // moved the view and came up over a link opens nothing.
  useEffect(() => {
    if (!presenting) return;
    const onDiagram = (e: Event) => {
      const el = e.target;
      return el instanceof Element && Boolean(wrapper.current?.contains(el)) && !el.closest('.cv-menu');
    };
    const refuse = (e: Event) => {
      if (!onDiagram(e)) return;
      e.stopImmediatePropagation();
      e.preventDefault();
    };
    const onLink = (e: Event) =>
      e.target instanceof Element && e.target.closest('.cv-glyph-link, .cv-node-link, .cv-note-link, .react-flow__attribution a') !== null;
    /** Where the button last went down on the diagram. */
    let pressedAt: { x: number; y: number } | null = null;
    const click = (e: MouseEvent) => {
      if (!onDiagram(e)) return;
      const from = pressedAt;
      if (onLink(e) && (!from || Math.hypot(e.clientX - from.x, e.clientY - from.y) < 4)) return;
      refuse(e);
    };
    // Two fingers are a pinch, which is the canvas's own to zoom with.
    let fingers = 0;
    const press = (e: PointerEvent) => {
      if (!onDiagram(e)) return;
      refuse(e);
      setMenu(null);
      pressedAt = { x: e.clientX, y: e.clientY };
      if (e.pointerType === 'touch') {
        fingers += 1;
        if (fingers > 1) {
          panFrom.current = null;
          return;
        }
      }
      if ((e.button === 0 || e.button === 1) && !panFrom.current) {
        presentFitted.current = false;
        grabAt(e.clientX, e.clientY);
      }
    };
    const lift = (e: PointerEvent) => {
      if (e.pointerType === 'touch') fingers = Math.max(0, fingers - 1);
    };
    const context = (e: MouseEvent) => {
      if (!onDiagram(e)) return;
      refuse(e);
      setMenu({ x: e.clientX, y: e.clientY, items: menus.current.presentMenu() });
    };
    const wheel = (e: Event) => {
      if (onDiagram(e)) presentFitted.current = false;
    };
    const over = (e: DragEvent) => {
      if (!onDiagram(e)) return;
      refuse(e);
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'none';
    };
    const refused = ['mousedown', 'dblclick', 'auxclick', 'dragstart', 'drop'] as const;
    window.addEventListener('pointerdown', press, true);
    window.addEventListener('click', click, true);
    window.addEventListener('pointerup', lift, true);
    window.addEventListener('pointercancel', lift, true);
    window.addEventListener('contextmenu', context, true);
    window.addEventListener('wheel', wheel, { capture: true, passive: true });
    window.addEventListener('dragover', over, true);
    for (const kind of refused) window.addEventListener(kind, refuse, true);
    return () => {
      window.removeEventListener('pointerdown', press, true);
      window.removeEventListener('click', click, true);
      window.removeEventListener('pointerup', lift, true);
      window.removeEventListener('pointercancel', lift, true);
      window.removeEventListener('contextmenu', context, true);
      window.removeEventListener('wheel', wheel, true);
      window.removeEventListener('dragover', over, true);
      for (const kind of refused) window.removeEventListener(kind, refuse, true);
    };
  }, [presenting, grabAt]);

  /* Double-click a spot on a link and write straight onto it.
     The empty text renders as an open caret; committing nothing removes
     it, so a stray double-click leaves no debris. */
  const onEdgeDoubleClick = useCallback(
    (event: React.MouseEvent, edge: TopoEdge) => {
      event.preventDefault();
      event.stopPropagation();
      const flow = rf.screenToFlowPosition({ x: event.clientX, y: event.clientY });
      const path = allPaths().get(edge.id);
      const at = (path && nearestFractionOnPath(path, flow.x, flow.y)) || 0.5;
      const texts = ((edge.data as LinkData | undefined)?.texts ?? []).concat({
        id: uid(),
        at,
        text: '',
      });
      useStore.getState().commit();
      useStore.getState().updateEdgeData(edge.id, { texts });
    },
    [rf],
  );
  const onPaneClick = useCallback(() => {
    const s = useStore.getState();
    s.select(null, null);
    // A multi-selection too: the lasso's and Shift-clicks' marks live
    // on the nodes themselves.
    const chosen = activePage(s.doc).nodes.filter((n) => n.selected);
    if (chosen.length) s.onNodesChange(chosen.map((n) => ({ type: 'select' as const, id: n.id, selected: false })));
    // And the links': React Flow lets go of the links it holds, which is
    // none on a page drawn from far out, and never one behind a chip or in
    // a folded site.
    const links = activePage(s.doc).edges.filter((e) => e.selected);
    if (links.length) s.onEdgesChange(links.map((e) => ({ type: 'select' as const, id: e.id, selected: false })));
    setMenu(null);
  }, []);
  const onNodeContextMenu = useCallback((e: React.MouseEvent, n: TopoNode) => {
    e.preventDefault();
    selectForMenu(n.id);
    setMenu({ x: e.clientX, y: e.clientY, items: menus.current.nodeMenu(n.id) });
  }, [selectForMenu]);
  const onEdgeContextMenu = useCallback((e: React.MouseEvent, edge: TopoEdge) => {
    e.preventDefault();
    // A line drawn for several links (into a folded site, or parallel ones
    // as one) is no link of the page: the selection stays as it is, and the
    // menu is the page's.
    if (isCollapsed(edge.id) || isFoldId(edge.id)) {
      setMenu({ x: e.clientX, y: e.clientY, items: menus.current.paneMenu(e.clientX, e.clientY) });
      return;
    }
    // On one of several selected links the selection stays as it
    // is, and the menu is for all of them.
    const several = edge.selected && activePage(useStore.getState().doc).edges.filter((x) => x.selected).length > 1;
    if (!several) useStore.getState().selectOnly(null, edge.id);
    setMenu({ x: e.clientX, y: e.clientY, items: menus.current.edgeMenu(edge.id) });
  }, []);
  // The frame a box leaves round what it caught is not a device, and
  // a right-click on it reached nobody: the web view's own menu came
  // up. It is the selection's menu.
  const onSelectionContextMenu = useCallback((e: React.MouseEvent, chosen: TopoNode[]) => {
    e.preventDefault();
    const first = chosen[0];
    if (first) setMenu({ x: e.clientX, y: e.clientY, items: menus.current.nodeMenu(first.id) });
  }, []);
  const onPaneContextMenu = useCallback((e: MouseEvent | React.MouseEvent) => {
    e.preventDefault();
    const ev = e as React.MouseEvent;
    // On a device of a page drawn from far out, the device's menu: there
    // is no element of it to be asked.
    const far = useFarView.getState();
    if (far.far && far.scene) {
      const at = rf.screenToFlowPosition({ x: ev.clientX, y: ev.clientY });
      const hit = deviceAt(far.scene, at.x, at.y, rf.getZoom());
      if (hit) {
        selectForMenu(hit.id);
        setMenu({ x: ev.clientX, y: ev.clientY, items: menus.current.nodeMenu(hit.id) });
        return;
      }
    }
    setMenu({ x: ev.clientX, y: ev.clientY, items: menus.current.paneMenu(ev.clientX, ev.clientY) });
  }, [rf, selectForMenu]);

  // What is drawn inside React Flow over the diagram, made here as one
  // element: while it is the same element, a render of CanvasFlow alone (a
  // frame of a drag) does not render any of it again.
  const minimap = settings.minimap;
  const minimapHealth = Boolean(pg.canvas.minimapHealth);
  const crumbs = !presenting && !printing && (trail.length > 0 || collapsed.length > 0 || folded.size > 0);
  const overlay = useMemo(
    () => (
      <>
        <AlignmentGuides />
        {/* The grid is drawn inside the page now, so it stops at the paper's
            edge. React Flow's own Background painted the whole viewport, which
            is what made the desk and the page look like one surface. */}
        <Page />
        <InkStrokes />
        {/* Every live link's travelling dots, on one canvas. */}
        {!printing && <LinkDots />}
        {!printing && <DiagnosisOverlay onChip={diagOnChip} onOpenFold={openFold} />}
        {chips.length > 0 && <ClusterChips chips={chips} onOpen={openChip} onSelect={toggleBehind} />}
        {crumbs && (
          <CanvasCrumbs
            trail={trail}
            fans={chips.filter((c) => c.kind === 'branch').length}
            sites={folded.size}
            hidden={hiddenDevices}
            onBack={backTo}
            onExpandAll={expandAll}
          />
        )}
        {minimap && <HealthMiniMap health={minimapHealth} ground={ground} nodes={shownNodes} large={view.nodes.length >= FAR_VIEW_MIN} />}
        {titleBlock && <BlueprintTitleBlock />}
        <EdgeHitLayer onHost={setHitHost} />
      </>
    ),
    [printing, crumbs, chips, openChip, toggleBehind, trail, folded.size, hiddenDevices, backTo, expandAll, minimap, minimapHealth, ground, diagOnChip, openFold, titleBlock, shownNodes, view.nodes.length],
  );

  return (
    <div
      className={`cv-canvas${panning ? ' is-panning' : ''}`}
      data-theme={blueprint ? theme : undefined}
      ref={wrapper}
      onPointerDownCapture={(e) => {
        if (e.button === 0) pointerHeld.current = { x: e.clientX, y: e.clientY };
        // A press on the canvas takes focus out of a panel's field.
        // Left there, a space meant for the canvas types into the field
        // instead, and the drag becomes a selection box.
        const active = document.activeElement as HTMLElement | null;
        if (
          active &&
          !wrapper.current?.contains(active) &&
          (['INPUT', 'TEXTAREA', 'SELECT'].includes(active.tagName) || active.isContentEditable)
        ) {
          active.blur();
        }
        // A press on a device of a page drawn from far out is the far
        // view's: a click that selects it or a drag that moves it. The pane
        // never hears of it, or it would start a selection box. Nor does
        // the browser act on it: left to, it puts a caret in the nearest
        // writing and the drag that follows selects every chip's text it
        // passes, which the next press on the page then drags away as
        // text where a box should have started.
        if (farHand.press?.(e)) {
          e.preventDefault();
          e.stopPropagation();
          return;
        }
        // Alt+drag on empty canvas draws a lasso instead of a box;
        // with Shift as well, what it catches is added to the selection.
        const onPane = (e.target as HTMLElement).classList?.contains('react-flow__pane');
        if (e.button === 0 && e.altKey && onPane && wrapper.current) {
          e.stopPropagation();
          e.preventDefault();
          const origin = wrapper.current.getBoundingClientRect();
          const adding = e.shiftKey;
          const screen: Point[] = [{ x: e.clientX, y: e.clientY }];
          let outline: Point[] = [{ x: e.clientX - origin.left, y: e.clientY - origin.top }];
          setLasso(outline);
          const move = (ev: PointerEvent) => {
            const next = addPoint(outline, { x: ev.clientX - origin.left, y: ev.clientY - origin.top });
            if (next !== outline) {
              outline = next;
              screen.push({ x: ev.clientX, y: ev.clientY });
              setLasso(outline);
            }
          };
          const up = () => {
            setLasso(null);
            const flow = screen.map((p) => rf.screenToFlowPosition(p));
            // Of what is drawn: a device folded away or filtered off still
            // has a place on the page, and the outline may go round it.
            const caught = new Set(lassoed(viewedNow.current.filter((n) => drawnNow.current.has(n.id)) as TopoNode[], flow));
            const nodes = activePage(useStore.getState().doc).nodes;
            useStore.getState().onNodesChange(
              nodes
                .filter((n) => (adding ? caught.has(n.id) && !n.selected : Boolean(n.selected) !== caught.has(n.id)))
                .map((n) => ({ type: 'select', id: n.id, selected: caught.has(n.id) || (adding && Boolean(n.selected)) })),
            );
            // And the links its outline goes across, the same way.
            // Far out the links are the far view's straight lines.
            const far = useFarView.getState();
            const lines = far.far && far.scene ? farLines(far.scene) : linkLines();
            const across = withFoldMembers(new Set(flow.length < 3 ? [] : linksThrough(lines, (p) => insidePolygon(p, flow), far.far ? 4 / rf.getZoom() : undefined)), rfStore.getState().edges);
            useStore.getState().onEdgesChange(
              activePage(useStore.getState().doc).edges
                .filter((e) => (adding ? across.has(e.id) && !e.selected : Boolean(e.selected) !== across.has(e.id)))
                .map((e) => ({ type: 'select' as const, id: e.id, selected: across.has(e.id) || (adding && Boolean(e.selected)) })),
            );
            // And what is folded away behind the devices it went round.
            const away = useStore.getState().selectFolded(caught, reachNow.current);
            if (caught.size === 0 && across.size > 0) useStore.getState().select(null, across.size === 1 ? [...across][0]! : null);
            if (caught.size > 0) useStore.getState().sayOfDiagram(`Lasso caught ${withFolded(t('plural.object', { count: [...caught].filter((id) => !isCollapsed(id)).length + away }), away)}${across.size ? ` and ${t('plural.link', { count: across.size })}` : ''}.`, 'selection');
            else if (across.size > 0) useStore.getState().sayOfDiagram(t('canvas.linksSelected', { links: t('plural.link', { count: across.size }) }), 'selection');
          };
          // A cancelled lasso catches nothing and leaves no outline behind.
          followPointer(window, move, up, () => setLasso(null));
        }
      }}
      onClickCapture={(e) => {
        // The click that ends a press the far view took is not a click on
        // empty canvas.
        if (farHand.swallowClick) {
          farHand.swallowClick = false;
          e.stopPropagation();
        }
      }}
      onDrop={onDrop}
      onDragOver={(e) => e.preventDefault()}
    >
      <ZoomBands
        root={wrapper}
        panning={panning}
        foldFans={foldFans}
        structure={structure}
        large={view.nodes.length >= FAR_VIEW_MIN}
        shown={shownNodes}
        farOff={farOff}
        printing={printing}
        presenting={presenting}
      />
      <EdgeMarkerDefs />
      <TraceMark />
      {lasso && lasso.length > 1 && (
        <svg className="cv-lasso" aria-hidden>
          <polygon points={lasso.map((p) => `${p.x},${p.y}`).join(' ')} />
        </svg>
      )}
      <EdgeHitHost.Provider value={hitHost}>
      <ManyLinksSelected.Provider value={manyLinks}>
      <CanvasFlow
        page={pg}
        structure={flowStructure}
        folded={folded}
        printing={printing}
        panning={panning}
        wheelMode={wheelMode}
        altDown={altDown}
        guidesLive={guidesLive}
        dragHeld={dragHeld}
        opening={opening}
        onOpen={openAt}
        farOff={farOff}
        onEdgeDoubleClick={onEdgeDoubleClick}
        onPaneClick={onPaneClick}
        onNodeContextMenu={onNodeContextMenu}
        onEdgeContextMenu={onEdgeContextMenu}
        onSelectionContextMenu={onSelectionContextMenu}
        onPaneContextMenu={onPaneContextMenu}
      >
        {overlay}
      </CanvasFlow>
      </ManyLinksSelected.Provider>
      </EdgeHitHost.Provider>
      {/* Rulers over the pane's edge, when the page asks for them. */}
      {(pg.canvas.rulers ?? false) && !presenting && <Rulers units={pg.canvas.rulerUnits ?? 'mm'} />}
      <ColourLegend />
      {/* Space held: a sheet over the whole canvas that takes the drag and
          moves the viewport itself.
      
          React Flow's own `panOnDrag` cannot do this, because a drag that
          begins over a device is captured by the device before the pane sees
          it — and a device is exactly where the pointer usually is. Turning
          the nodes off instead does not work either: React Flow sets
          pointer-events on them inline, where no stylesheet reaches. A sheet
          on top is the one thing that reliably gets the pointer first. */}
      {panning && (
        <div
          className="cv-pan-sheet"
          onPointerDown={(e) => {
            // Any button: whichever one is under the hand while the space bar
            // is held is the one doing the panning.
            e.preventDefault();
            handPress.current = e.button === 0 ? { x: e.clientX, y: e.clientY } : null;
            if (!panFrom.current) grabAt(e.clientX, e.clientY);
          }}
          onClick={(e) => {
            // Shift is the hand, and a press with it that went nowhere is a
            // click: it adds what is under it to the selection.
            const from = handPress.current;
            handPress.current = null;
            if (from && e.shiftKey && Math.hypot(e.clientX - from.x, e.clientY - from.y) < 4) addToSelectionAt(e.clientX, e.clientY);
          }}
          // A right press is a context menu everywhere unless it is refused
          // here, and in WebKitGTK refusing it is also what keeps the rest of
          // the drag coming.
          onContextMenu={(e) => e.preventDefault()}
          onMouseDown={(e) => e.preventDefault()}
        />
      )}
      <FilterPill />
      <InkTools />
      <GuidePanel />
      {help && <ShortcutHelp onClose={() => setHelp(false)} />}
      {palette && (
        <CommandPalette
          onClose={() => setPalette(false)}
          commands={paletteCommands}
          onGoTo={(item) => {
            if (!item.nodeId) return;
            if (item.pageId && item.pageId !== doc.activePageId) useStore.getState().setActivePage(item.pageId);
            const id = item.nodeId;
            // After the page has rendered, select it and bring it into view.
            window.setTimeout(() => {
              const s = useStore.getState();
              const nodes = s.doc.pages.find((p) => p.id === s.doc.activePageId)?.nodes ?? [];
              s.onNodesChange(nodes.map((n) => ({ type: 'select' as const, id: n.id, selected: n.id === id })));
              s.select(id, null);
              fitDrawn(0.1, { ids: new Set([id]), maxZoom: 1.5, duration: 300 });
            }, 60);
          }}
          onAddShape={(type) => {
            const box = document.querySelector('.cv-canvas')?.getBoundingClientRect();
            const at = rf.screenToFlowPosition({ x: (box?.left ?? 0) + (box?.width ?? 800) / 2, y: (box?.top ?? 0) + (box?.height ?? 600) / 2 });
            placeByHand(makeDeviceNode(type as DeviceType, at.x, at.y));
            useStore.getState().setStatusMessage(`Added ${DEVICE_LABEL[type as DeviceType]} in the middle of the view.`);
          }}
        />
      )}
      {finding && <FindBox onClose={() => setFinding(false)} />}
      {menu && <ContextMenu x={menu.x} y={menu.y} items={menu.items} onClose={() => setMenu(null)} />}
      <PageTabs />
    </div>
  );
}
