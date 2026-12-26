import { memo, useCallback, useContext, useEffect, useMemo, useRef, useState, useSyncExternalStore, type CSSProperties, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import {
  BaseEdge,
  useReactFlow,
  getBezierPath,
  getSmoothStepPath,
  getStraightPath,
  useStore as useFlowStore,
  type EdgeProps,
  type ReactFlowState,
} from '@xyflow/react';

import { followPointer } from '../../lib/pointerDrag';
import { EdgeLabelRenderer, ViewportPortal } from '../flowLayers';
import type { DeviceNodeData, HealthStatus, LinkData } from '../../types/domain';
import type { TopoNode } from '../../state/store';
import { useStore } from '../../state/store';
import { linkViewOf, useSameFields } from '../../state/canvasSelectors';
import { shouldAnimate } from '../../health/evaluate';
import { STATUS_COLOR_DARK, canvasPalette, statusColors } from '../../theme';
import { capPath, capsFor, doubleStroke, strokeFor } from '../../lib/linkStyle';
import { doublePath } from '../../lib/doublePath';
import { BLUEPRINT_THEME, CANVAS_INK, WAN_BOLT_PATH, blueprintCaps, blueprintStroke } from '../../themes/blueprint-classic';
import { lineColourOf } from '../../lib/drawnLinks';
import { LinksInSightOnly, ManyLinksSelected } from './manyLinks';
import { withJumps } from '../../lib/lineJumps';
import { cableTag, centreLabel } from '../../lib/cables';
import { cssOf } from '../../lib/textStyle';
import { CORNER_RADIUS } from '../../lib/avoidRoute';
import { type LinkLayout, canvasShapeOf, orthoPoints } from '../../lib/linkLayout';
import { linkPath } from '../../lib/linkPath';
import { SIGHT_KEEP, SIGHT_MARGIN, hopWindow, isLongLink, hopsInWindow, lineInSight, sightLineOf } from '../../lib/flowCull';
import { fractionWhereYReaches, nearestFraction, pointAtFraction } from '../../lib/pathMeasure';
import type { Side } from '../../lib/routeLinks';
import { linkLayoutOf, useLabelShift, useLinkLayout } from '../../state/linkLayoutStore';
import { sameLinkProps } from '../../lib/flowMemo';
import { centreLines, labelLines, labelSize } from '../../lib/linkLabels';
import { segmentMidpoints, waypointRoute } from '../../lib/waypointRoute';
import { activePage, pageNodeById } from '../../lib/pages';
import { anySelected } from '../../lib/sameLinks';
import { fillAmong, labelInkVars } from '../../lib/backdrop';
import { bezierPath, type Side as BezierSide } from '../../lib/bezierPath';
import { SIDE_TO_POSITION } from '../../lib/floatingAnchor';
import { centreLabelFraction, portChipBox, portLabelAnchors, shortPortLabel } from '../../lib/portLabels';
import { portScale, subscribePortScale } from './portScale';
import { chipPush, chipPushKey, forgetChip, registerChip, subscribeChips } from './chipRegistry';
import { portCountOf, portedOf, portsAlong } from '../../lib/portPoints';
import { portSideFor } from '../../lib/ringHit';
import { dragSegment, pathVertices, segmentGrips } from '../../lib/elbowRoute';
import {
  MAX_EDGES_FOR_JUMPS,
  forgetPath,
  jumpPointsOf,
  rankOf,
  registerPath,
  subscribeHopLimit,
  subscribeJumps,
  subscribePaths,
  subscribeTooManyForHops,
} from './pathRegistry';
import { setTraced, tracedEdge } from './traced';
import { setDots } from './dotStreams';
import { t } from '../../i18n';
import { useEdgeHitHost, type EdgeLayerHosts } from './edgeHitLayer';
import { useFoldView } from '../../state/foldView';
import { drawnUnder, dropEnd, endDragAt, leftOwnDevice, nameUnder, registerEndDrag, releaseEnd, useLinkGesture, type EndDragOptions, type PressLike } from './endDrag';

/** Kept as a named export because the diagram exporter and several panels
 *  import it. The canvas uses the ground-aware set instead. */
export const STATUS_COLOR = STATUS_COLOR_DARK;

/**
 * How far along a link its port labels sit, as a fraction from each end.
 *
 * It was 0.16, which is fine for a single link and unreadable for a switch
 * with five: every link leaves the same handle, so at a sixth of the way along
 * they had not diverged yet and all five labels landed on the same spot. A
 * third of the way along is past the fan-out, where the links have separated
 * by roughly the spacing between the devices they run to.
 */
const PORT_LABEL_AT = 0.32;

/** A point at a fraction along the drawn path; null for a path with no
 *  length — callers fall back to the straight chord. Measured with
 *  arithmetic (lib/pathMeasure.ts), not by asking the browser. */
const pointAt = pointAtFraction;

/** The fraction along the path nearest to a point — how a dragged label is
 *  kept on its link: the cursor roams, the label takes the closest
 *  spot on the line. Exported for the canvas, which uses it to place a
 *  double-clicked text at the spot that was clicked. */
export function nearestFractionOnPath(edgePath: string, x: number, y: number): number | null {
  const f = nearestFraction(edgePath, x, y);
  return f === null ? null : Math.min(0.97, Math.max(0.03, f));
}

const noSubscribe = () => () => {};
const NO_HOPS: readonly { x: number; y: number }[] = [];

/** Dot travel time in seconds. Deliberately not derived from RTT: a constant
 *  speed keeps the animation a status indicator rather than a fake throughput
 *  gauge. Warning is slower purely as a second, non-color cue. */
const SPEED_SECONDS: Partial<Record<HealthStatus, number>> = {
  healthy: 2.2,
  warning: 4.4,
};

/** Where along the gap a link makes its turn.
 *
 *  Six links off the same side of a switch all turn at the halfway point and
 *  their long runs lie exactly on top of one another; the diagram is not wrong
 *  but no single cable can be followed through it. Moving the turn shifts the
 *  whole run, which pulls them apart.
 *
 *  Lanes alternate either side of the middle with a growing step, so the first
 *  link is exactly where it always was and a diagram with no crowding looks
 *  untouched. Clamped well short of the ends, where a run would end up tucked
 *  against a device instead of between two. */
function laneStep(lane: number): number {
  if (lane <= 0) return 0.5;
  const magnitude = 0.075 * Math.ceil(lane / 2);
  const shifted = 0.5 + (lane % 2 === 1 ? -magnitude : magnitude);
  return Math.min(0.82, Math.max(0.18, shifted));
}

function pathFor(
  type: LinkData['pathType'],
  p: Parameters<typeof getBezierPath>[0],
  lane = 0,
  curvature?: number,
) {
  switch (type) {
    case 'straight':
      return getStraightPath({
        sourceX: p.sourceX,
        sourceY: p.sourceY,
        targetX: p.targetX,
        targetY: p.targetY,
      });
    case 'step':
      return getSmoothStepPath({ ...p, borderRadius: 0, stepPosition: laneStep(lane) });
    case 'smoothstep':
      return getSmoothStepPath({ ...p, borderRadius: CORNER_RADIUS, stepPosition: laneStep(lane) });
    default:
      // Our own cubic, because React Flow's getBezierPath ignores the
      // `curvature` option in this version — every value drew the identical
      // path, which is why the curve handle appeared to do nothing.
      return bezierPath({
        sourceX: p.sourceX,
        sourceY: p.sourceY,
        targetX: p.targetX,
        targetY: p.targetY,
        sourcePosition: p.sourcePosition as BezierSide | undefined,
        targetPosition: p.targetPosition as BezierSide | undefined,
        curvature,
      });
  }
}

/**
 * What a link draws above the devices, in React Flow's label layer: its hit
 * band into the layer's shared SVG and everything else into the layer's one
 * host for labels. Without a layer mounted, the link reaches the label layer
 * through a renderer of its own, with an SVG of its own for the band.
 */
function InLabelLayer({ hosts, band, children }: { hosts: EdgeLayerHosts | null; band: ReactNode; children: ReactNode }) {
  if (hosts) {
    return (
      <>
        {createPortal(band, hosts.hit)}
        {createPortal(children, hosts.labels)}
      </>
    );
  }
  return (
    <EdgeLabelRenderer>
      <svg className="cv-edge-hit" width="0" height="0" overflow="visible" aria-hidden>
        {band}
      </svg>
      {children}
    </EdgeLabelRenderer>
  );
}

/** The text a link shows when pointed at: what plugs into what, the port
 *  at each end, or the two devices when it has no port names. How it was
 *  found, its health and its rule are in the link's details instead. */
function linkTooltip(p: { source: string; target: string; data: LinkData }): string {
  const { source, target, data } = p;
  // Read when the text is built, on hover, rather than subscribed to: a
  // label changed on either device would otherwise re-render the link for a
  // text nobody is reading.
  const page = activePage(useStore.getState().doc);
  // A port-channel lists its members from the discovery note; a plain link
  // shows A's port and B's.
  const nameOf = (node: TopoNode | undefined, nodeId: string) => (node?.data as DeviceNodeData | undefined)?.label ?? nodeId;
  const sp = data.sourcePortLabel?.trim();
  const tp = data.targetPortLabel?.trim();
  const bundleMembers = /(\d+) bundled ports?: ([^\n]+)/.exec(data.notes ?? '');
  const ends = {
    a: nameOf(pageNodeById(page, source), source),
    aPort: sp || '?',
    b: nameOf(pageNodeById(page, target), target),
    bPort: tp || '?',
  };
  if (!sp && !tp) return t('link.tip.ends', ends);
  return bundleMembers ? t('link.tip.portChannel', { ...ends, members: bundleMembers[2]! }) : t('link.tip.ports', ends);
}

/** Whether two lists of hops are the same hops in the same order. */
function sameHops(a: readonly { x: number; y: number }[], b: readonly { x: number; y: number }[]): boolean {
  return a === b || (a.length === b.length && a.every((p, i) => p.x === b[i]!.x && p.y === b[i]!.y));
}

function LiveEdgeInner(props: EdgeProps) {
  const hitHost = useEdgeHitHost();
  const {
    id,
    source,
    target,
    sourceX: rawSourceX,
    sourceY: rawSourceY,
    targetX: rawTargetX,
    targetY: rawTargetY,
    sourcePosition: rawSourcePosition,
    targetPosition: rawTargetPosition,
    selected: ownSelected,
  } = props;
  const data = (props.data ?? {}) as LinkData;
  // The handles a link is edited by show only for one selected by itself.
  const several = useContext(ManyLinksSelected);
  const alone = Boolean(ownSelected) && !several;
  // Live while the curve handle is dragged; the store learns the
  // final value on release.
  const [curveDrag, setCurveDrag] = useState<number | null>(null);

  // Everything this link reads from the store, in one selector compared
  // field by field: a write elsewhere gives back equal fields and the link
  // does not re-render. It reads its two devices, never the whole document,
  // so a device dragged anywhere else leaves it alone.
  const isLeader = data.kind === 'leader';
  // Parallel links folded into this one line, or, on the middle link of a
  // group opened by hand, the fold it can go back into.
  const fold = (props.data as { fold?: { count: number; members: string[] } } | undefined)?.fold;
  const foldOpen = (props.data as { foldOpen?: string } | undefined)?.foldOpen;
  // Faded by a filter or a focus: the canvas fades the line, which is in
  // React Flow's own group, and what is written on the link is in a layer of
  // its own and fades by this.
  const faded = (props.data as { dimmed?: boolean } | undefined)?.dimmed ? ' is-dimmed' : '';
  // The project's choice of when port labels show. Hidden, there are no
  // chips to draw, place or push apart; the names stay on the link and in
  // the inspector.
  const portMode = useStore((s) => s.doc.portLabels ?? 'always');
  const sourcePortFull = portMode === 'hidden' ? undefined : data.sourcePortLabel || undefined;
  const targetPortFull = portMode === 'hidden' ? undefined : data.targetPortLabel || undefined;
  // Written in the short form a diagram uses; the full name is the chip's
  // tooltip.
  const sourcePortText = useMemo(() => (sourcePortFull ? shortPortLabel(sourcePortFull) : undefined), [sourcePortFull]);
  const targetPortText = useMemo(() => (targetPortFull ? shortPortLabel(targetPortFull) : undefined), [targetPortFull]);
  const wantsPortChips = Boolean(sourcePortFull || targetPortFull);
  // Shown always, a chip grows as the view zooms out, in a few steps and
  // within a limit, so it stays readable rather than shrinking to nothing.
  // Its size on the page is what it is placed and pushed apart by, so
  // chips that grow still keep off each other and off the device's name.
  const scales = wantsPortChips && portMode === 'always';
  const portK = useSyncExternalStore(scales ? subscribePortScale : noSubscribe, () => (scales ? portScale() : 1));
  // The links that are this same cable written again: drawn as this line.
  const laid = useLinkLayout(id);
  const same = fold ? undefined : laid?.same;
  const sameMembers = useMemo(() => (same ? [id, ...same] : undefined), [id, same]);
  // Each of them is still listed wherever links are, and can be chosen
  // there: this line is the only place on the page to show that, so it is
  // drawn selected when any of them is. Its handles stay this link's own.
  const standsForSelected = useStore((s) => (sameMembers ? anySelected(activePage(s.doc).edges, sameMembers, s.selectedEdgeId) : false));
  const selected = Boolean(ownSelected) || standsForSelected;
  const {
    reduceMotion, ground, theme, sourceKind, sourceType, targetKind, targetType, nodeStyle, jumpsEnabled, status, along,
    sourceSelected, sourceNameBlock, sourceBoxBottom, sourceStatusRoom, targetSelected, targetNameBlock, targetBoxBottom, targetStatusRoom,
    picked, fills,
  } = useStore(useSameFields((s) => linkViewOf(s, {
    id, source, target, leader: isLeader, portChips: wantsPortChips, labelled: wantsPortChips || Boolean(data.label),
    ...(fold ? { members: fold.members } : sameMembers ? { members: sameMembers } : {}),
  })));

  // Where each end meets its device is the page's decision, not this link's:
  // which point of a device's ring a link takes depends on the other links at
  // that device, and which track its middle run takes on the other links in
  // the same channel. The canvas lays the page out once (`layoutLinks`) and
  // this link reads its own entry — its two ends and, when it is orthogonal,
  // its corners. Shadowing the plain `sourceX`/`sourceY` names below, rather
  // than threading differently-named points through the rest of the component,
  // is what keeps every line after this — path, port labels, the corner drag
  // — unaware of where the numbers came from.
  const shapeOf = canvasShapeOf(nodeStyle);
  const boxOf = (n: TopoNode) => {
    const b = shapeOf(n);
    return { x: b.x, y: b.y, w: b.w, h: b.h };
  };
  // A glyph device is drawn as a round icon with a ring round it; a card, a
  // note or a drawn rectangle is a box.
  const isRound = (n: TopoNode) => shapeOf(n).round;

  // Of its two devices the link reads only what it draws from them — whether
  // each is selected and the name block hanging under a round glyph — so a
  // note typed on one leaves it alone. Where they *are* comes from the
  // layout, which follows a device mid-drag; reading the drag here as well
  // re-rendered a moving link twice a frame.

  // While an end is actively being dragged (see dragAnchorEnd below), it
  // follows the cursor — sliding round the ring of the device it is over —
  // and the document learns where it landed once, on release.
  const [anchorDrag, setAnchorDrag] = useState<{
    which: 'source' | 'target';
    x: number;
    y: number;
    /** The side of the device the end is on, when it is on one, and the
     *  outline's normal there when a curve leaves along it. */
    side?: Side;
    n?: { x: number; y: number };
    /** Where the pointer is: the end may be drawn elsewhere on the device. */
    pointer?: { x: number; y: number };
    /** The device and connection point the end has snapped to; with no
     *  point, the device alone, the end left for the layout to place. */
    snapTo?: string;
    anchor?: { x: number; y: number };
    /** The port snapped to, and the device whose ports are shown. */
    port?: { k: number; name: string };
    near?: string;
  } | null>(
    null,
  );
  const lay = useMemo<LinkLayout | null>(() => {
    if (!laid) return null;
    if (!anchorDrag) return laid;
    const was = anchorDrag.which === 'source' ? laid.s : laid.t;
    const end = { x: anchorDrag.x, y: anchorDrag.y, side: anchorDrag.side ?? was.side, ...(anchorDrag.n ? { n: anchorDrag.n } : {}) };
    const s = anchorDrag.which === 'source' ? end : laid.s;
    const t = anchorDrag.which === 'target' ? end : laid.t;
    return { ...laid, s, t, points: laid.points ? orthoPoints(s, t) : null };
  }, [laid, anchorDrag]);
  // A link React Flow is drawing before the page has been laid out — or one
  // whose device is missing — falls back to the handles React Flow measured.
  const sourceX = lay ? lay.s.x : rawSourceX;
  const sourceY = lay ? lay.s.y : rawSourceY;
  const targetX = lay ? lay.t.x : rawTargetX;
  const targetY = lay ? lay.t.y : rawTargetY;
  const sourcePosition = lay ? SIDE_TO_POSITION[lay.s.side] : rawSourcePosition;
  const targetPosition = lay ? SIDE_TO_POSITION[lay.t.side] : rawTargetPosition;

  // `status` comes through the store rather than the evaluator here, so the
  // diagram export resolves link status the same way the canvas does.

  const wps = useMemo(() => data.waypoints ?? [], [data.waypoints]);
  const [edgePath, labelX, labelY] = useMemo(() => {
    if (lay) {
      const drawn = linkPath(data.pathType, lay, wps, curveDrag ?? data.curvature);
      return [drawn.path, drawn.labelX, drawn.labelY] as [string, number, number];
    }
    return pathFor(data.pathType === 'auto' || data.pathType === 'avoid' ? 'smoothstep' : (data.pathType ?? 'smoothstep'), {
      sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition,
    }, data.lane ?? 0, curveDrag ?? data.curvature);
  }, [data.pathType, data.lane, data.curvature, curveDrag, wps, lay, sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition]);

  // A leader (`isLeader`) points a note at what it is about. It is an
  // annotation, not a cable: nothing travels along it, it carries no health,
  // and it does not hop over the links it crosses.
  // The link the pointer is on is marked by a stylesheet rule (TraceMark),
  // so pointing at a link changes one rule rather than re-rendering every
  // link on the page, and changes the look of no other link.
  // A link nobody is watching is a drawing's line, in a neutral grey —
  // not the colour of a probe that has not answered.
  const color = status === 'unknown' ? canvasPalette(ground).linkNeutral : statusColors(ground)[status];
  // A leader carries nothing, so nothing travels along it.
  const animate = !isLeader && shouldAnimate(status, reduceMotion);
  const duration = SPEED_SECONDS[status] ?? 3;
  const direction = data.direction ?? 'forward';
  // What the link is goes into the stroke — a bundle doubled, a tunnel
  // dashed, a logical hop dotted, a transit circuit heavier — so it still
  // reads when every label is hidden.
  const plainStroke = strokeFor(data, status);
  // Blueprint Classic strokes a link by what it joins rather than by what
  // is watching it: its role's colour and width, the alarm colour dashed
  // when it is down. A colour given by hand, or a drawn link no device
  // confirms, keeps its own colour; what the link is keeps its dash.
  const bp = theme === BLUEPRINT_THEME && !isLeader
    ? blueprintStroke(
        data,
        status,
        { kind: sourceKind, deviceType: sourceType },
        { kind: targetKind, deviceType: targetType },
        CANVAS_INK,
        {
          own: (data.colorMode === 'fixed' && data.color) || data.drawnCheck === 'unmet' ? lineColourOf(data, ground) : null,
          warning: statusColors(ground).warning,
          kindDash: status === 'down' ? undefined : plainStroke.dash,
        },
      )
    : null;
  const stroke = bp ? { ...plainStroke, width: bp.width, dash: bp.dash } : plainStroke;
  const width = isLeader ? (data.width ?? 2) : stroke.width;
  // The line can be given a colour of its own — a fibre run, a carrier
  // circuit, a VLAN — without the link ceasing to be a live one. Everything
  // that reports health keeps the status colour: the travelling dots, the
  // halo, the arrowheads and the dash pattern. Only the line itself changes,
  // so a red link that is up still reads as up.
  // A colour someone picked to stand out on black is invisible on white, so
  // it is darkened just enough to be seen rather than overridden, which would
  // lose the choice entirely.
  const lineColor = isLeader
    ? 'var(--text-faint)'
    : (bp?.color ?? lineColourOf(data, ground) ?? color);
  const double = !isLeader && stroke.double;
  // A traced path points its links the way the packet goes (`along`).

  // Register the plain path and read the others', so a crossing can be found.
  // What is registered is never the hopped path, or an edge redrawing itself
  // with hops would set every other edge recomputing.
  useEffect(() => {
    registerPath(id, edgePath);
  }, [id, edgePath]);
  useEffect(() => () => forgetPath(id), [id]);
  // The tooltip's element exists only while the pointer is on the link: a
  // `<title>` in every link's hit band is one more element per link for the
  // engine to carry through every pan, to describe links nobody is pointing
  // at.
  const [tipped, setTipped] = useState(false);
  // A link deleted while the pointer was on it would otherwise leave its id
  // traced, and a new link given the same id would come up marked.
  useEffect(() => () => {
    if (tracedEdge() === id) setTraced(null);
  }, [id]);

  // Re-ranked when the registry settles, or a chip keeps a stale rank after
  // its parallel neighbour appears. Only for a link with port chips to
  // place, and recomputed only when its own path or rank changes.
  const rank = useSyncExternalStore(wantsPortChips ? subscribePaths : noSubscribe, () => (wantsPortChips ? rankOf(id) : 0));
  // What each end's chip has to clear — the glyph's name block,
  // which hangs under its box — and how wide the chips and the centre label are.
  const nameBottomOf = (block: number | null, boxBottom: number | null, bottom: number | undefined) =>
    block === null || boxBottom === null ? null : (bottom ?? boxBottom) + block;
  const sourceNameBottom = nameBottomOf(sourceNameBlock, sourceBoxBottom, laid?.sBottom);
  const targetNameBottom = nameBottomOf(targetNameBlock, targetBoxBottom, laid?.tBottom);
  const centreText = centreLabel(data);
  // As wide as its longest line: the breaks typed into a label are lines.
  const centreW = centreText ? labelSize(centreLines(data)).w + 4 : 0;
  const ownLines = useMemo(() => labelLines(data.label), [data.label]);
  const anchors = useMemo(
    () => (wantsPortChips
      ? portLabelAnchors({
        id,
        path: edgePath,
        rank,
        centreW,
        k: portK,
        source: { text: sourcePortText, nameBottom: sourceNameBottom, spare: sourceStatusRoom },
        target: { text: targetPortText, nameBottom: targetNameBottom, spare: targetStatusRoom },
      })
      : null),
    [wantsPortChips, id, edgePath, rank, sourceNameBottom, targetNameBottom, sourceStatusRoom, targetStatusRoom, centreW, sourcePortText, targetPortText, portK],
  );
  // Each chip is registered where it would rest, and pushed clear of every
  // other link's chips in one pass. A chip dragged into place is registered
  // as fixed: it stays, and the others move round it.
  // Listening for this link's own two offsets, not for the register's
  // version: every link with a port label used to re-render each time any
  // chip anywhere settled.
  const pushKey = useSyncExternalStore(wantsPortChips ? subscribeChips : noSubscribe, () => (wantsPortChips ? chipPushKey(id) : ''));
  void pushKey;
  const sourceChip = portChipBox(`${id}:s`, anchors?.s, sourcePortText, data.sourcePortAt, edgePath, portK);
  const targetChip = portChipBox(`${id}:t`, anchors?.t, targetPortText, data.targetPortAt, edgePath, portK);
  // A chip is registered again when its place or size changes, or when its
  // anchors were worked out again: the places it may be pushed to follow
  // them, and are not read here (reading them works them out).
  const sourceChipKey = sourceChip && `${sourceChip.x},${sourceChip.y},${sourceChip.w},${sourceChip.h},${sourceChip.ux},${sourceChip.uy},${sourceChip.fixed ?? false}`;
  const targetChipKey = targetChip && `${targetChip.x},${targetChip.y},${targetChip.w},${targetChip.h},${targetChip.ux},${targetChip.uy},${targetChip.fixed ?? false}`;
  useEffect(() => {
    if (sourceChip) registerChip(sourceChip);
    else forgetChip(`${id}:s`);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the key and the anchors are the chip
  }, [id, sourceChipKey, anchors]);
  useEffect(() => {
    if (targetChip) registerChip(targetChip);
    else forgetChip(`${id}:t`);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the key and the anchors are the chip
  }, [id, targetChipKey, anchors]);
  useEffect(() => () => {
    forgetChip(`${id}:s`);
    forgetChip(`${id}:t`);
  }, [id]);
  // Shown on hover, a chip waits until its link or the device at its end
  // is selected or pointed at (`is-on-hover`; the pointed-at half is the
  // stylesheet rule for the traced link and for the device under the
  // pointer, which finds the chip by `data-node`). Shown always, every chip is drawn at
  // every zoom the labels are drawn at, a crowded device's too: the chips
  // grow and are pushed apart along their links instead.
  // Selected (`picked`) means either way it can be: on the canvas, or
  // through the store from a table row or the inspector.
  // Where one of a link's two chips found no free place along it, neither is
  // drawn (`is-crowded`), rather than one drawn where it reads as another
  // link's port or as the port at the far end, unless the link is selected
  // or pointed at. That is so at every zoom: the chips and the room between
  // the links are enlarged alike.
  const chipClass = (end: 'source' | 'target', endSelected: boolean, crowded: boolean | undefined) =>
    `cv-edge-label cv-edge-port nodrag nopan${portMode === 'hover' && !selected && !endSelected && picked !== 'link' && picked !== end ? ' is-on-hover' : ''}${crowded && !selected && picked !== 'link' ? ' is-crowded' : ''}${faded}`;
  // Grown with the zoom, from the canvas's own size for the text; a size
  // set on the link's port labels by hand still has the last word.
  const chipSize = portK === 1 ? undefined : { fontSize: `calc(var(--canvas-text-xs) * ${portK})` };
  const sourcePush = chipPush(`${id}:s`);
  const targetPush = chipPush(`${id}:t`);

  // The centre label and any flat text slide along the link and
  // never leave it. While a drag is live the fraction is local state; the
  // store learns it once on release, as one undoable edit.
  const rf = useReactFlow();
  const [dragAt, setDragAt] = useState<{ key: string; at: number } | null>(null);
  const dragRef = useRef<{ key: string; at: number } | null>(null);
  const [editingText, setEditingText] = useState<string | null>(null);
  const beginLabelDrag = useCallback(
    // The start may be a function, worked out on press. Worked out on
    // every render it measured the whole path for every labelled end of every
    // link, each time anything moved.
    (key: string, startAt: number | (() => number)) => (e: React.PointerEvent) => {
      if (e.button !== 0) return;
      e.stopPropagation();
      e.preventDefault();
      const el = e.currentTarget as HTMLElement;
      el.setPointerCapture(e.pointerId);
      dragRef.current = { key, at: typeof startAt === 'function' ? startAt() : startAt };
      setDragAt(dragRef.current);
      const move = (ev: PointerEvent) => {
        const flow = rf.screenToFlowPosition({ x: ev.clientX, y: ev.clientY });
        const at = nearestFractionOnPath(edgePath, flow.x, flow.y);
        if (at !== null) {
          dragRef.current = { key, at };
          setDragAt(dragRef.current);
        }
      };
      const up = () => {
        const final = dragRef.current;
        dragRef.current = null;
        setDragAt(null);
        if (!final) return;
        const store = useStore.getState();
        store.commit();
        if (final.key === 'label') {
          store.updateEdgeData(id, { labelAt: final.at });
        } else if (final.key === 'sourcePort') {
          store.updateEdgeData(id, { sourcePortAt: final.at });
        } else if (final.key === 'targetPort') {
          store.updateEdgeData(id, { targetPortAt: final.at });
        } else {
          store.updateEdgeData(id, {
            texts: (data.texts ?? []).map((t) =>
              t.id === final.key ? { ...t, at: final.at } : t,
            ),
          });
        }
      };
      followPointer(el, move, up, () => {
        dragRef.current = null;
        setDragAt(null);
      });
    },
    [edgePath, id, rf, data.texts],
  );
  // Lucidchart-style routing handles. A selected link shows a filled
  // square at each waypoint (drag to move, double-click to remove) and a
  // hollow circle at each segment midpoint (drag to bend a new one in). The
  // drag runs on window listeners so a handle re-rendering mid-drag does not
  // drop it, and stops propagation so React Flow starts no selection.
  const [wpDrag, setWpDrag] = useState<{ points: { x: number; y: number }[] } | null>(null);
  const wpDragRef = useRef<{ points: { x: number; y: number }[] } | null>(null);
  // eslint-disable-next-line react-hooks/refs -- latest-value ref, read only by listeners and callbacks after render
  wpDragRef.current = wpDrag;
  const dragWaypoint = (startPoints: { x: number; y: number }[], index: number) =>
    (e: React.PointerEvent) => {
      if (e.button !== 0) return;
      e.stopPropagation();
      let points = startPoints.map((p) => ({ ...p }));
      setWpDrag({ points });
      const move = (ev: PointerEvent) => {
        const f = rf.screenToFlowPosition({ x: ev.clientX, y: ev.clientY });
        points = points.map((p, i) => (i === index ? { x: f.x, y: f.y } : p));
        setWpDrag({ points });
      };
      const up = () => {
        setWpDrag(null);
        const store = useStore.getState();
        store.commit();
        store.updateEdgeData(id, { waypoints: points });
      };
      followPointer(window, move, up, () => setWpDrag(null));
    };

  // Dragging either end of the link off its device's own bounding
  // box anywhere around it, rather than snapping between the 4 fixed sides.
  // A ref alongside the state a plain closure over `anchorDrag` would go
  // stale on — `up` runs long after the render that created it.
  const anchorDragRef = useRef(anchorDrag);
  // eslint-disable-next-line react-hooks/refs -- latest-value ref, read only by listeners and callbacks after render
  anchorDragRef.current = anchorDrag;
  const dragAnchorEnd = (which: 'source' | 'target', opts?: EndDragOptions) => (e: PressLike) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.preventDefault();
    const ownId = which === 'source' ? source : target;
    let giveUp = () => {};
    // The ported device under the pointer, whose ports are drawn.
    const portedUnder = (f: { x: number; y: number }) => {
      const nodes = activePage(useStore.getState().doc).nodes;
      const tolerance = 14 / Math.max(0.1, rf.getZoom());
      return nodes.find((n) => {
        if (!isRound(n) || portCountOf(portedOf(n.data as DeviceNodeData)) === 0) return false;
        const b = boxOf(n);
        return f.x >= b.x - tolerance && f.x <= b.x + b.w + tolerance && f.y >= b.y - tolerance && f.y <= b.y + b.h + tolerance;
      })?.id;
    };
    // Near a connection point of the device under the pointer — or, off
    // every device, of the end's own device — the end snaps to it and a ring
    // shows where it will land.
    const move = (ev: PointerEvent) => {
      const f = rf.screenToFlowPosition({ x: ev.clientX, y: ev.clientY });
      const drawn = new Set(rf.getNodes().map((node) => node.id));
      const at = endDragAt({ which, ownId, otherId: which === 'source' ? target : source, f, zoom: rf.getZoom(), shapeOf, under: drawnUnder(ev.clientX, ev.clientY), named: nameUnder(ev.clientX, ev.clientY), drawn });
      // Taken through its device's ring, the end goes round that device
      // and no further: away from it, the drag is whatever its taker makes
      // of it, and the end is back where it was.
      if (opts?.leaves) {
        const own = activePage(useStore.getState().doc).nodes.find((n) => n.id === ownId);
        if (!own || leftOwnDevice(at, shapeOf(own), f, rf.getZoom(), ownId)) {
          giveUp();
          opts.leaves(ev);
          return;
        }
      }
      setAnchorDrag({ ...at, near: portedUnder(f) });
    };
    const finish = () => {
      setAnchorDrag(null);
      useLinkGesture.getState().set(false);
    };
    const up = () => {
      // Read inside a pointer listener, not during render.
      const final = anchorDragRef.current;
      finish();
      if (!final) return;
      dropEnd({ edgeId: id, which, source, target, final, drawn: new Set(rf.getNodes().map((node) => node.id)), shapeOf });
    };
    useLinkGesture.getState().set(true);
    giveUp = followPointer(window, move, up, finish);
  };
  // The ring band of a device takes hold of this link's ends through here.
  const startEndRef = useRef(dragAnchorEnd);
  // eslint-disable-next-line react-hooks/refs -- latest-value ref, read only by listeners and callbacks after render
  startEndRef.current = dragAnchorEnd;
  // A fold of parallel links stands for several links and has no ends of
  // its own to move.
  const isFold = fold !== undefined;
  useEffect(() => (isFold ? undefined : registerEndDrag(id, (which, e, opts) => startEndRef.current(which, opts)(e))), [id, isFold]);

  // A step link's segment grip. Dragging slides the run orthogonally
  // (dragSegment keeps every corner at 90°); a press-and-hold that never moves
  // resets the whole line to automatic.
  const pathKind = data.pathType ?? 'smoothstep';
  const isElbow = pathKind === 'step' || pathKind === 'smoothstep';
  const isBezier = pathKind === 'bezier';
  // Dragging the curve handle away from the straight line between the
  // ends bows the curve; React Flow's curvature is that bow as a fraction of
  // the span, so the pointer's perpendicular distance maps straight onto it.
  const dragCurve = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    const chord = Math.hypot(targetX - sourceX, targetY - sourceY) || 1;
    const midX = (sourceX + targetX) / 2;
    const midY = (sourceY + targetY) / 2;
    const ux = (targetX - sourceX) / chord;
    const uy = (targetY - sourceY) / chord;
    let latest: number | null = null;
    const move = (ev: PointerEvent) => {
      const f = rf.screenToFlowPosition({ x: ev.clientX, y: ev.clientY });
      // Distance from the chord, perpendicular.
      const perp = Math.abs((f.x - midX) * -uy + (f.y - midY) * ux);
      latest = Math.min(3, Math.max(0, (perp / chord) * 2.4));
      setCurveDrag(latest);
    };
    const up = () => {
      setCurveDrag(null);
      if (latest !== null) {
        const store = useStore.getState();
        store.commit();
        store.updateEdgeData(id, { curvature: Math.round(latest * 100) / 100 });
      }
    };
    followPointer(window, move, up, () => setCurveDrag(null));
  };
  const dragElbow = (vertices: { x: number; y: number }[], index: number) =>
    (e: React.PointerEvent) => {
      if (e.button !== 0) return;
      e.stopPropagation();
      const startX = e.clientX;
      const startY = e.clientY;
      let moved = false;
      let stop = () => {};
      const hold = window.setTimeout(() => {
        if (moved) return;
        stop();
        const store = useStore.getState();
        store.commit();
        store.updateEdgeData(id, { waypoints: [] }); // press-and-hold resets
      }, 550);
      const move = (ev: PointerEvent) => {
        if (!moved && Math.hypot(ev.clientX - startX, ev.clientY - startY) < 3) return;
        moved = true;
        window.clearTimeout(hold);
        const f = rf.screenToFlowPosition({ x: ev.clientX, y: ev.clientY });
        setWpDrag({ points: dragSegment(vertices, index, f) });
      };
      const up = () => {
        window.clearTimeout(hold);
        const final = wpDragRef.current;
        setWpDrag(null);
        if (moved && final) {
          const store = useStore.getState();
          store.commit();
          store.updateEdgeData(id, { waypoints: final.points });
        }
      };
      stop = followPointer(window, move, up, () => {
        window.clearTimeout(hold);
        setWpDrag(null);
      });
    };

  const commitText = useCallback(
    (textId: string, value: string) => {
      const store = useStore.getState();
      const trimmed = value.trim();
      store.commit();
      store.updateEdgeData(id, {
        texts: trimmed
          ? (data.texts ?? []).map((t) => (t.id === textId ? { ...t, text: trimmed } : t))
          : (data.texts ?? []).filter((t) => t.id !== textId),
      });
      setEditingText(null);
    },
    [id, data.texts],
  );
  // An untouched label slides down past the source's name when the
  // middle of a short link would sit on it.
  const restingFraction = useMemo(() => {
    if (data.labelAt !== undefined || !centreText || sourceNameBottom === null) return 0.5;
    const len = Math.hypot(targetX - sourceX, targetY - sourceY);
    const dirY = len ? (targetY - sourceY) / len : 0;
    const byChord = centreLabelFraction({ len, endY: sourceY, dirY, nameBottom: sourceNameBottom });
    if (byChord === 0.5) return 0.5;
    // On the drawn path, which bends: the fraction where it is past the name.
    const onPath = fractionWhereYReaches(edgePath, sourceNameBottom + 10);
    return onPath === null ? byChord : Math.min(0.75, Math.max(0.5, onPath));
  }, [data.labelAt, centreText, sourceX, sourceY, targetX, targetY, sourceNameBottom, edgePath]);
  const labelFraction = dragAt?.key === 'label' ? dragAt.at : (data.labelAt ?? restingFraction);
  // How far this label is written from its place so as to lie on no other
  // link's label. One placed by hand, or being dragged, is where it is put.
  const pageShift = useLabelShift(id);
  const shifted = data.labelAt === undefined && dragAt?.key !== 'label';
  const labelShift = shifted ? pageShift.dy : 0;
  const labelShiftX = shifted ? pageShift.dx : 0;
  const labelPoint =
    labelFraction === 0.5 && dragAt?.key !== 'label'
      ? null // untouched links keep React Flow's own midpoint
      : pointAt(edgePath, labelFraction);
  // A port label is draggable the same way the centre label is.
  // Unset keeps portAnchors' fixed-distance-from-each-end placement (the
  // parallel-cable stacking fix) — only a link someone has
  // actually dragged switches to a stored fraction along the path.
  const sourcePortFraction = dragAt?.key === 'sourcePort' ? dragAt.at : data.sourcePortAt;
  const sourcePortPoint = sourcePortFraction === undefined ? null : pointAt(edgePath, sourcePortFraction);
  const sourcePortAnchorX = anchors ? anchors.s.x + sourcePush.dx : sourceX + (targetX - sourceX) * PORT_LABEL_AT;
  const sourcePortAnchorY = anchors ? anchors.s.y + sourcePush.dy : sourceY + (targetY - sourceY) * PORT_LABEL_AT;
  const targetPortFraction = dragAt?.key === 'targetPort' ? dragAt.at : data.targetPortAt;
  const targetPortPoint = targetPortFraction === undefined ? null : pointAt(edgePath, targetPortFraction);
  const targetPortAnchorX = anchors ? anchors.t.x + targetPush.dx : targetX + (sourceX - targetX) * PORT_LABEL_AT;
  const targetPortAnchorY = anchors ? anchors.t.y + targetPush.dy : targetY + (sourceY - targetY) * PORT_LABEL_AT;
  // A label lying on a filled shape takes ink that reads on that fill.
  const sourceInkX = sourcePortPoint ? sourcePortPoint.x : sourcePortAnchorX;
  const sourceInkY = sourcePortPoint ? sourcePortPoint.y : sourcePortAnchorY;
  const targetInkX = targetPortPoint ? targetPortPoint.x : targetPortAnchorX;
  const targetInkY = targetPortPoint ? targetPortPoint.y : targetPortAnchorY;
  const centreInkX = (labelPoint ? labelPoint.x : labelX) + labelShiftX;
  const centreInkY = (labelPoint ? labelPoint.y : labelY) + labelShift;
  const sourceInk = useMemo(() => (sourcePortText ? fillAmong(fills, sourceInkX, sourceInkY) : undefined), [sourcePortText, fills, sourceInkX, sourceInkY]);
  const targetInk = useMemo(() => (targetPortText ? fillAmong(fills, targetInkX, targetInkY) : undefined), [targetPortText, fills, targetInkX, targetInkY]);
  const centreInk = useMemo(() => (data.label ? fillAmong(fills, centreInkX, centreInkY) : undefined), [data.label, fills, centreInkX, centreInkY]);
  const livePath = wpDrag
    ? lay
      ? linkPath(data.pathType, lay, wpDrag.points).path
      : waypointRoute({ x: sourceX, y: sourceY }, wpDrag.points, { x: targetX, y: targetY }).path
    : edgePath;
  // A leader is an annotation. Hopping it over the cables it crosses would
  // say it is one of them. A route bent by hand is drawn as it was bent.
  const hopping = jumpsEnabled && !isLeader && wps.length === 0;
  // Sized to the line. A 5px hop on a 6px cable is a wobble; the arc has
  // to clear the line it is hopping to read as a hop at all.
  const hopRadius = Math.max(5, (data.width ?? 2) * 2.6);
  // This link's own crossings, as of the settled register: it re-renders when
  // they change, not whenever some other link's path does.
  const hopsChanged = useCallback((told: () => void) => subscribeJumps(id, told), [id]);
  const everyHop = useSyncExternalStore(hopping ? hopsChanged : noSubscribe, () => (hopping ? jumpPointsOf(id, hopRadius * 2) : NO_HOPS));
  // On a page drawn only where it is in sight, the hops by the window: a
  // link that runs the length of the page is drawn with the few it has
  // there, not with every one along it (lib/flowCull.ts). The same list
  // for as long as the same hops are in it, so the path is written again
  // only when one comes or goes.
  const inSightOnly = useContext(LinksInSightOnly);
  // A long link's alone; a short one is drawn as on any page.
  const hopsApart = inSightOnly && isLongLink(sourceX, sourceY, targetX, targetY);
  const windowed = hopsApart && everyHop.length > 0;
  // Asked of the view as it moves, and answered with the list it gave last
  // while the same hops are in it: the link is drawn again when one of its
  // own hops comes or goes, not each time the window has moved on.
  const hopsKept = useRef<{ window: string; of: typeof everyHop; hops: typeof everyHop } | null>(null);
  const hops = useFlowStore(
    useCallback(
      (s: ReactFlowState) => {
        if (!windowed) return everyHop;
        const window = hopWindow(s.transform, s.width, s.height);
        const kept = hopsKept.current;
        if (kept && kept.window === window && kept.of === everyHop) return kept.hops;
        const now = hopsInWindow(everyHop, window);
        const hops = kept && sameHops(kept.hops, now) ? kept.hops : now;
        hopsKept.current = { window, of: everyHop, hops };
        return hops;
      },
      [windowed, everyHop],
    ),
  );
  // `drawnPath` is the line; `hopPath` its hops where they are drawn in a
  // path of their own, which is on a long link of a page drawn only where
  // it is in sight: such a page is painted again on every frame of a pan,
  // and an arc in a long link is what costs most there (lib/lineJumps.ts).
  const [drawnPath, hopPath, hopsDrawn] = useMemo((): [string, string, number] => {
    if (wps.length > 0 || wpDrag) return [livePath, '', 0];
    if (hops.length === 0) return [edgePath, '', 0];
    // A hop no longer on the path — the link has moved since the register
    // settled — is not drawn; `withJumps` only cuts hops into its own runs.
    const tally = { hops: 0 };
    const apart = hopsApart ? { d: '' } : undefined;
    const line = withJumps(edgePath, hops as { x: number; y: number }[], hopRadius, { apart, tally });
    return [line, apart?.d ?? '', tally.hops];
  }, [edgePath, livePath, wps.length, wpDrag, hops, hopRadius, hopsApart]);
  // What is pointed at, and what glows round the line: the line without
  // its hops where those are apart, so there is no gap in either.
  const wholePath = hopPath ? edgePath : drawnPath;
  // A bundle is two thin lines with whatever is under the link showing
  // between them, each a path of its own: see doublePath.ts.
  const pair = useMemo(() => (double ? doubleStroke(width, selected) : null), [double, width, selected]);
  const pairPath = useMemo(() => (pair ? doublePath(drawnPath, pair.off) : ''), [pair, drawnPath]);
  const pairHops = useMemo(() => (pair && hopPath ? doublePath(hopPath, pair.off) : ''), [pair, hopPath]);

  const dash = isLeader ? (data.lineStyle === 'solid' ? undefined : '4 4') : stroke.dash;
  const caps = isLeader
    ? { start: data.startCap ?? 'none', end: data.endCap ?? 'none' }
    : capsFor(theme === BLUEPRINT_THEME ? blueprintCaps(data) : data, along);

  // The dots that travel a live link are not drawn here: the link says what
  // its stream is, and one canvas draws every stream on the page in a single
  // pass (see dotStreams.ts for why). Six a link — three, each with a trailing
  // companion — and as many again, thinner, coming back on a two-way link.
  const flowsForward = direction === 'forward' || direction === 'both' || direction === 'none';
  const flowsBack = direction === 'reverse' || direction === 'both';
  useEffect(() => {
    setDots(id, animate ? { path: edgePath, color, duration, forward: flowsForward, reverse: flowsBack } : null);
  }, [id, animate, edgePath, color, duration, flowsForward, flowsBack]);
  useEffect(() => () => setDots(id, null), [id]);
  const dotCount = animate ? (Number(flowsForward) + Number(flowsBack)) * 6 : 0;

  // What the link is, said when the pointer is on it and only then:
  // working out its rule and its ports for every link on every render was
  // work for a text nobody was reading.
  const tooltip = tipped
    ? linkTooltip({ source, target, data })
    : undefined;

  // Markers are defined per link rather than once per status, because a link
  // can now carry a colour of its own and a shape of its own at each end.
  // A marker in a shared <defs> cannot see the colour of the path using it.
  const startShape = capPath(caps.start);
  const endShape = capPath(caps.end);
  const markerEnd = endShape ? `url(#cv-cap-${id}-end)` : undefined;
  const markerStart = startShape ? `url(#cv-cap-${id}-start)` : undefined;

  const capMarker = (which: 'start' | 'end', shape: { d: string; filled: boolean }) => (
    <marker
      id={`cv-cap-${id}-${which}`}
      markerWidth="12"
      markerHeight="12"
      refX={which === 'end' ? 8 : 0}
      refY="4"
      orient={which === 'end' ? 'auto' : 'auto-start-reverse'}
      markerUnits="strokeWidth"
    >
      <path
        d={shape.d}
        // As style, not attributes: the colour may be a CSS variable, which
        // an SVG attribute does not resolve.
        style={{ fill: shape.filled ? lineColor : 'none', stroke: lineColor, strokeWidth: shape.filled ? 0 : 1.4 }}
      />
    </marker>
  );

  // The band that makes the link clickable above the devices (see below).
  const band = (
          <path
            data-id={id}
            d={wholePath}
            className="nodrag nopan"
            // Not while a button is held: a pan or a drag passing over links is
            // not pointing at any of them, and tracing each in turn flickered
            // the whole diagram — and at 5,000 links cost most of every frame.
            onPointerEnter={(e) => {
              if (e.buttons === 0) {
                setTraced(id);
                setTipped(true);
              }
            }}
            onPointerLeave={() => {
              setTraced(null);
              setTipped(false);
            }}
            onPointerDown={(e) => {
              // Ahead of the pane's own handler, which would clear the
              // selection this is making.
              e.stopPropagation();
              useStore.getState().select(null, id);
            }}
          >
            {tooltip && <title>{tooltip}</title>}
          </path>
  );

  const lineStyle: CSSProperties = {
    stroke: lineColor,
    strokeWidth: isLeader ? 1 : pair ? pair.width : selected ? width + 1.5 : width,
    strokeDasharray: dash,
    opacity: isLeader ? 0.85 : status === 'disabled' ? 0.55 : 1,
    // Colour changes ease rather than snapping, so a status flip reads as
    // a transition instead of a jump cut.
    transition: 'stroke 350ms ease, stroke-width 150ms ease',
  };

  return (
    <>
      {(startShape || endShape) && (
        <defs>
          {startShape && capMarker('start', startShape)}
          {endShape && capMarker('end', endShape)}
        </defs>
      )}
      {/* The drawn body is the children of React Flow's own group for this
          link (g.react-flow__edge), which a focus or filter dims; a group of
          our own around them cost an element per link. */}
      {/* Halo. A wider, translucent copy of the line reads as a glow without an
          SVG filter — a per-edge drop-shadow is the expensive way to do this.
          Translucent by its stroke's opacity, which looks the same on a path
          that draws only a stroke: an element's own opacity makes it a group
          of its own for the compositor, one more per live link. */}
      {animate && (
        <path
          d={wholePath}
          fill="none"
          stroke={color}
          strokeWidth={width + 6}
          strokeLinecap="round"
          strokeOpacity={0.13}
          className="cv-edge-halo"
        />
      )}

      {/* Selected: a band under the line in the selection colour, never the
          link's own. A link nobody checks is grey, and a grey glow on a dark
          page said nothing. A stroke and not a shadow, so a box let go over a
          site, which selects every link it catches, costs a stroke each. */}
      {selected && (
        <path d={wholePath} fill="none" stroke="var(--canvas-accent)" strokeWidth={width + 9} strokeLinecap="round" strokeOpacity={0.5} className="cv-edge-glow" />
      )}

      {/* A flowing dash crawl under the dots was tried here and cut: SMIL on
          stroke-dashoffset animates an attribute on the main thread, and cost
          ~2.5 fps of the 60 fps budget at 30 animated edges. The dots turned
          out to be the same kind of cost at scale, which is why they are on
          a canvas now; they already carry direction, so the crawl bought
          very little. */}

      <BaseEdge
        id={id}
        path={pairPath || drawnPath}
        data-kind={double ? 'bundle' : undefined}
        data-dots={dotCount || undefined}
        data-hops={hopsDrawn || undefined}
        // Where a solid line stops for a hop drawn beside it, it ends
        // square: half its width on, which is the foot of the hop's arc,
        // so no notch is left where the two meet.
        style={hopPath && !dash ? { ...lineStyle, strokeLinecap: 'square' } : lineStyle}
        markerEnd={double ? undefined : markerEnd}
        markerStart={double ? undefined : markerStart}
        // The engine's own wide, invisible path is what makes a thin line
        // practical to point at below the devices; the band in the label
        // layer does the same above them and carries the tooltip. A third
        // path here used to duplicate both. Where the hops are apart the
        // line stops at each, so the wide path is drawn here, whole.
        interactionWidth={hopPath ? 0 : 18}
      />
      {hopPath && (
        <>
          <path d={pairHops || hopPath} fill="none" className="cv-edge-hops" style={lineStyle} />
          <path d={wholePath} fill="none" strokeOpacity={0} strokeWidth={18} className="react-flow__edge-interaction" />
        </>
      )}
      {/* The arrowheads of a double line go on a path of their own, down its
          middle and at the link's own scale: one for the two lines. */}
      {double && (markerEnd || markerStart) && (
        <path d={wholePath} fill="none" stroke="none" strokeWidth={width} markerEnd={markerEnd} markerStart={markerStart} />
      )}

      {status === 'down' && (
        <circle cx={labelX} cy={labelY} r={4} fill={STATUS_COLOR.down} opacity={0.9} />
      )}

      {/* The band that makes a link clickable where it matters.

          The wide transparent path above lives in React Flow's edge layer,
          which is drawn *below* the node layer. So a click only reaches a
          link where no device box covers it — and a device's box is square
          and 76px across whatever shape is drawn inside it. Two devices a
          hand's width apart on screen leave no clickable line at all: every
          point on it is inside one box or the other, and clicking the line
          selects a device instead. Measured before fixing: at 130px between
          centres 13 of 21 sample points along the line still reached it, at
          95px two, and at 85px none.

          This copy sits in the label layer, which the endpoint handles
          already use to get above the nodes. It is narrow — 12px, six
          either side of the line — so it catches a deliberate click on a
          visible line without taking the device underneath it away from the
          pointer. */}
      <InLabelLayer hosts={hitHost} band={band}>
        {bp?.wan && (
          // A carrier circuit: a bolt at the middle of the line.
          <svg
            className={`cv-bp-bolt${faded}`}
            data-edge={id}
            width="14"
            height="14"
            viewBox="-7 -7 14 14"
            style={{ transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY}px)` }}
            aria-hidden
          >
            <path d={WAN_BOLT_PATH} />
          </svg>
        )}
        {fold && (
          <button
            type="button"
            className={`cv-link-fold nodrag nopan${faded}`}
            data-edge={id}
            data-status={status}
            title={t('link.fold.hint')}
            style={{ transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY}px)` }}
            onClick={(e) => {
              e.stopPropagation();
              useFoldView.getState().openFold(id);
            }}
          >
            {t('link.fold', { count: fold.count })}
          </button>
        )}
        {sameMembers && (
          <span
            className={`cv-link-fold is-same nodrag nopan${faded}`}
            data-edge={id}
            data-status={status}
            title={t('link.same.hint', { count: sameMembers.length })}
            style={{ transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY + (data.label ? 16 : 0)}px)` }}
          >
            {t('link.fold', { count: sameMembers.length })}
          </span>
        )}
        {foldOpen && (
          <button
            type="button"
            className={`cv-link-unfold nodrag nopan${faded}`}
            data-fold={foldOpen}
            title={t('link.foldBack.hint')}
            style={{ transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY + 16}px)` }}
            onClick={(e) => {
              e.stopPropagation();
              useFoldView.getState().closeFold(foldOpen);
            }}
          >
            {t('link.foldBack')}
          </button>
        )}
        {sourcePortText ? (
          <div
            className={chipClass('source', sourceSelected, sourcePush.hidden)}
            data-edge={id}
            data-end="source"
            data-node={source}
            title={sourcePortFull}
            style={{
              ...chipSize,
              transform: `translate(-50%, -50%) translate(${
                sourcePortPoint ? sourcePortPoint.x : sourcePortAnchorX
              }px, ${sourcePortPoint ? sourcePortPoint.y : sourcePortAnchorY}px)`,
              ...labelInkVars(sourceInk),
              ...cssOf(data.portLabelStyle),
            }}
            onPointerDown={beginLabelDrag(
              'sourcePort',
              () => sourcePortFraction ?? nearestFractionOnPath(edgePath, sourcePortAnchorX, sourcePortAnchorY) ?? 0.1,
            )}
          >
            {sourcePortText}
          </div>
        ) : null}

        {data.label || cableTag(data) ? (
          <div
            className={`cv-edge-label cv-edge-center${ownLines.length > 1 ? ' is-lines' : ''}${faded}`}
            data-edge={id}
            data-shift={labelShift || labelShiftX ? `${labelShiftX},${labelShift}` : undefined}
            style={{
              transform: `translate(-50%, -50%) translate(${(labelPoint ? labelPoint.x : labelX) + labelShiftX}px, ${
                (labelPoint ? labelPoint.y : labelY) + labelShift
              }px)`,
              borderColor: color,
              ...labelInkVars(centreInk),
              ...cssOf(data.labelStyle),
            }}
            title={tooltip}
            onPointerEnter={(e) => {
              if (e.buttons === 0) setTipped(true);
            }}
            onPointerLeave={() => setTipped(false)}
            onPointerDown={beginLabelDrag('label', labelFraction)}
          >
            {/* A dot in the link's status colour, hollow when nothing is
                watching: a "?" before every label made a documented diagram
                look undocumented. */}
            <span className="cv-edge-dot" style={{ background: status === 'unknown' ? 'transparent' : color, borderColor: color }} aria-hidden />
            {/* What the cable is, ahead of what it is for. */}
            {cableTag(data) && (
              <span className={`cv-cable-tag${data.label ? ' has-label' : ''}`}>{cableTag(data)}</span>
            )}
            {/* The breaks typed into a label are its lines. One line is
                written as it always was. */}
            {ownLines.length > 1 ? (
              <span className="cv-edge-lines">
                {ownLines.map((line, i) => <span key={i}>{line}</span>)}
              </span>
            ) : data.label}
          </div>
        ) : null}

        {(data.texts ?? []).map((t) => {
          const at = dragAt?.key === t.id ? dragAt.at : t.at;
          const pt = pointAt(edgePath, at) ?? {
            x: sourceX + (targetX - sourceX) * at,
            y: sourceY + (targetY - sourceY) * at,
          };
          const editing = editingText === t.id || t.text === '';
          return (
            <div
              key={t.id}
              className={`cv-edge-flat nodrag nopan${faded}`}
              style={{ transform: `translate(-50%, -50%) translate(${pt.x}px, ${pt.y}px)` }}
              onPointerDown={editing ? undefined : beginLabelDrag(t.id, at)}
              onDoubleClick={(e) => {
                e.stopPropagation();
                setEditingText(t.id);
              }}
            >
              {editing ? (
                <input
                  autoFocus
                  defaultValue={t.text}
                  onPointerDown={(e) => e.stopPropagation()}
                  onKeyDown={(e) => {
                    e.stopPropagation();
                    if (e.key === 'Enter') commitText(t.id, (e.target as HTMLInputElement).value);
                    if (e.key === 'Escape') commitText(t.id, t.text);
                  }}
                  onBlur={(e) => commitText(t.id, e.target.value)}
                />
              ) : (
                t.text
              )}
            </div>
          );
        })}

        {/* What is taken hold of stands over the devices, not among the
            labels under them. */}
        {(alone || anchorDrag) && <ViewportPortal>
        {/* A step link edits by segment grips that slide orthogonally;
            A straight or curved link edits by free vertex/midpoint
            handles. One or the other, never both. */}
        {alone && isElbow &&
          segmentGrips(pathVertices(livePath)).map((g) => (
            <div
              key={`grip-${g.index}`}
              className="cv-edge-grip nodrag nopan"
              title={t('liveEdge.dragToMoveThis')}
              style={{ transform: `translate(-50%, -50%) translate(${g.at.x}px, ${g.at.y}px)` }}
              onPointerDown={dragElbow(pathVertices(livePath), g.index)}
            />
          ))}
        {alone && isBezier && !lay?.past && (
          <div
            className="cv-edge-curve nodrag nopan"
            title={t('liveEdge.dragToChangeHow')}
            style={{ transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY}px)` }}
            onPointerDown={dragCurve}
            onDoubleClick={(e) => {
              e.stopPropagation();
              const store = useStore.getState();
              store.commit();
              store.updateEdgeData(id, { curvature: undefined });
            }}
          />
        )}
        {alone && !isElbow && !isBezier &&
          (wpDrag?.points ?? wps).map((w, i) => (
            <div
              key={`wp-${i}`}
              className="cv-edge-waypoint nodrag nopan"
              style={{ transform: `translate(-50%, -50%) translate(${w.x}px, ${w.y}px)` }}
              onPointerDown={dragWaypoint(wpDrag?.points ?? wps, i)}
              onDoubleClick={(e) => {
                e.stopPropagation();
                const store = useStore.getState();
                store.commit();
                store.updateEdgeData(id, { waypoints: (wpDrag?.points ?? wps).filter((_, j) => j !== i) });
              }}
            />
          ))}
        {alone && !isElbow && !isBezier &&
          segmentMidpoints({ x: sourceX, y: sourceY }, wpDrag?.points ?? wps, { x: targetX, y: targetY }).map((m, i) => (
            <div
              key={`mid-${i}`}
              className="cv-edge-addpoint nodrag nopan"
              style={{ transform: `translate(-50%, -50%) translate(${m.x}px, ${m.y}px)` }}
              onPointerDown={(e) => {
                const base = wpDrag?.points ?? wps;
                const inserted = [...base];
                inserted.splice(i, 0, { x: m.x, y: m.y });
                dragWaypoint(inserted, i)(e);
              }}
            />
          ))}

        {/* Drag either end anywhere around its own device's
            perimeter. Double-click puts that one end back on automatic —
            the other end's own anchor, if it has one, is untouched. */}
        {/* The ports of the device under the pointer, as ticks along
            the side they answer on (`portSideFor`), and the name of the one snapped to. One
            pixel, not none: an <svg> sized 0 is not rendered. */}
        {anchorDrag?.near && (() => {
          const on = activePage(useStore.getState().doc).nodes;
          const n = on.find((x) => x.id === anchorDrag.near);
          if (!n) return null;
          const [ownId, otherId] = anchorDrag.which === 'source' ? [source, target] : [target, source];
          const other = on.find((x) => x.id === otherId);
          const box = boxOf(n);
          const ported = portedOf(n.data as DeviceNodeData);
          const side = portSideFor(n, shapeOf(n), n.id === ownId || n.id === otherId, anchorDrag.pointer ?? { x: anchorDrag.x, y: anchorDrag.y }, other && shapeOf(other));
          return (
            <svg className="cv-port-ticks" data-node={n.id} data-side={side} width="1" height="1" overflow="visible" aria-hidden>
              {portsAlong(box, ported, side).map((p) => (
                <circle key={p.k} cx={p.at.x} cy={p.at.y} r={anchorDrag.port?.k === p.k && anchorDrag.snapTo === n.id ? 3.5 : 2} className={anchorDrag.port?.k === p.k && anchorDrag.snapTo === n.id ? 'is-on' : ''}>
                  <title>{p.name}</title>
                </circle>
              ))}
            </svg>
          );
        })()}
        {anchorDrag?.snapTo && (
          <div
            className="cv-connection-snap"
            aria-hidden
            style={{ transform: `translate(-50%, -50%) translate(${anchorDrag.x}px, ${anchorDrag.y}px)` }}
          >
            {anchorDrag.port && <span className="cv-connection-snap-name">{anchorDrag.port.name}</span>}
          </div>
        )}
        {alone && (
          <>
            <div
              className="cv-edge-endpoint nodrag nopan"
              title={t('liveEdge.dragToAttachThis')}
              style={{ transform: `translate(-50%, -50%) translate(${sourceX}px, ${sourceY}px)` }}
              onPointerDown={dragAnchorEnd('source')}
              onDoubleClick={(e) => {
                e.stopPropagation();
                releaseEnd(id, 'source');
              }}
            />
            <div
              className="cv-edge-endpoint nodrag nopan"
              title={t('liveEdge.dragToAttachThis')}
              style={{ transform: `translate(-50%, -50%) translate(${targetX}px, ${targetY}px)` }}
              onPointerDown={dragAnchorEnd('target')}
              onDoubleClick={(e) => {
                e.stopPropagation();
                releaseEnd(id, 'target');
              }}
            />
          </>
        )}
        </ViewportPortal>}

        {targetPortText ? (
          <div
            className={chipClass('target', targetSelected, targetPush.hidden)}
            data-edge={id}
            data-end="target"
            data-node={target}
            title={targetPortFull}
            style={{
              ...chipSize,
              transform: `translate(-50%, -50%) translate(${
                targetPortPoint ? targetPortPoint.x : targetPortAnchorX
              }px, ${targetPortPoint ? targetPortPoint.y : targetPortAnchorY}px)`,
              ...labelInkVars(targetInk),
              ...cssOf(data.portLabelStyle),
            }}
            onPointerDown={beginLabelDrag(
              'targetPort',
              () => targetPortFraction ?? nearestFractionOnPath(edgePath, targetPortAnchorX, targetPortAnchorY) ?? 0.9,
            )}
          >
            {targetPortText}
          </div>
        ) : null}
      </InLabelLayer>
    </>
  );
}

/** Arrow markers, one per status colour, mounted once by the canvas. */
export function EdgeMarkerDefs() {
  const statuses = Object.keys(STATUS_COLOR) as HealthStatus[];
  return (
    <svg style={{ position: 'absolute', width: 0, height: 0 }} aria-hidden>
      <defs>
        {statuses.map((s) => (
          <marker
            key={s}
            id={`cv-arrow-${s}`}
            markerWidth="12"
            markerHeight="12"
            refX="9"
            refY="4"
            orient="auto"
          >
            <path d="M0,0 L8,4 L0,8 z" fill={STATUS_COLOR[s]} />
          </marker>
        ))}
        {statuses.map((s) => (
          <marker
            key={`rev-${s}`}
            id={`cv-arrow-rev-${s}`}
            markerWidth="12"
            markerHeight="12"
            refX="-1"
            refY="4"
            orient="auto"
          >
            <path d="M8,0 L0,4 L8,8 z" fill={STATUS_COLOR[s]} />
          </marker>
        ))}
      </defs>
    </svg>
  );
}

/**
 * A link that is the same cable as an earlier one on the page is not drawn:
 * that one's line stands for both, with a count beside it. The link itself
 * is kept as it was, in the project and in every list of links.
 */
function LiveEdgeOrSame(props: EdgeProps) {
  const laid = useLinkLayout(props.id);
  const fold = (props.data as { fold?: unknown } | undefined)?.fold;
  // On a page drawn only where it is in sight, a link is kept for as long
  // as the box round its two devices touches the window, which for two
  // devices far apart is always. It draws itself only while some of its
  // line is by the window (lib/flowCull.ts); selected, it is drawn wherever
  // it is, with whatever is being done to it.
  const { pathType, waypoints, curvature } = (props.data ?? {}) as Partial<LinkData>;
  const line = useMemo(() => (laid ? sightLineOf(pathType, laid, waypoints ?? [], curvature) : null), [laid, pathType, waypoints, curvature]);
  const asked = useContext(LinksInSightOnly) && !props.selected;
  // Taken up nearer the window than it is let go at.
  const drawn = useRef(true);
  const inSight = useFlowStore(
    useCallback(
      (s: ReactFlowState) => !asked || !line || lineInSight(line, s.transform, s.width, s.height, drawn.current ? SIGHT_KEEP : SIGHT_MARGIN),
      [line, asked],
    ),
  );
  useEffect(() => {
    drawn.current = inSight;
  }, [inSight]);
  if (laid?.under && fold === undefined) return null;
  if (!inSight) return null;
  return <LiveEdgeInner {...props} />;
}

// Not for the points React Flow measured, once the page has laid the link
// out: see lib/flowMemo.ts.
const laidOut = (id: string) => linkLayoutOf(id) !== undefined;
export const LiveEdge = memo(LiveEdgeOrSame, (a, b) => sameLinkProps(a, b, laidOut));

// Said in the status line when a page first has more crossings than are
// drawn with hops; the register says it once for a page. After what the
// line already says: it comes a moment after a layout, whose own line says
// how to undo it. Alone it is about the page; after another line, it goes
// when that one does.
function sayAfter(said: string): void {
  const { statusMessage, setStatusMessage, sayOfDiagram } = useStore.getState();
  if (statusMessage && !statusMessage.includes(said)) setStatusMessage(`${statusMessage} ${said}`);
  else sayOfDiagram(said);
}
subscribeHopLimit(() => sayAfter(t('canvas.hopsLimited')));
// And when a page has more links drawn than hops are found for, so that
// none has any: once for a page, and again as the answer when hops are
// switched on for it.
subscribeTooManyForHops(() => sayAfter(t('canvas.hopsOff', { limit: MAX_EDGES_FOR_JUMPS.toLocaleString() })));
