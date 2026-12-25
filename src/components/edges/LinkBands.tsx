/**
 * The ring band: where a new link is drawn from.
 *
 * A device under the pointer shows a band along its outline, the ring round
 * a glyph or the edge of a box, of the same width on screen at every zoom
 * (narrower on a device drawn very small, which keeps a middle to be moved
 * by). A press anywhere on it starts a link, a line follows the pointer, and the
 * link is made where it is let go: anywhere on another device, its middle,
 * its band or its name; on empty canvas, or with Escape, nothing is made.
 * The end let go on the band stays at that point of it when that is on the
 * side of its device facing the other one; otherwise, and always at the
 * device the link was pressed out of, the layout places the end, on the
 * facing side. No port is named at either end: none is shown while a link
 * is drawn.
 *
 * Where a link already ends on the band, a press takes hold of that end and
 * slides it round the device. It does no more than that: dragged away from
 * the device the end goes back, and the drag is a new link from the point
 * pressed, as from anywhere else on the band. Links end at the middle of
 * the side facing their other device, which is where the next link from
 * that side is drawn from; taken to the next device, the end moved the link
 * that was there and made no new one.
 *
 * One layer for the whole canvas, drawn above the devices, rather than an
 * element on every device: the band is drawn only for the device the pointer
 * is on, for the selected ones and while a link is being drawn. One of
 * React Flow's own handles stays on every device, hidden and not
 * connectable: it draws no link to a device without one.
 */
import { memo, useCallback, useEffect, useMemo, useState } from 'react';
import { useReactFlow, useStore as useFlowStore, useStoreApi, type ReactFlowState } from '@xyflow/react';

import { t } from '../../i18n';
import { ViewportPortal } from '../flowLayers';
import { useStore, type TopoNode } from '../../state/store';
import { activePage } from '../../lib/pages';
import { followPointer } from '../../lib/pointerDrag';
import { steadyFrom } from '../../lib/steady';
import { RING_GAP, ROUNDED_RADIUS, canvasShapeOf, cloudOutline, type Pt, type Shape } from '../../lib/linkLayout';
import { linkLayoutOf } from '../../state/linkLayoutStore';
import { useDragOverlay } from '../../state/dragOverlay';
import {
  bandDeviceAt,
  bandGesture,
  bandReach,
  bodyAt,
  drawnLinkEnds,
  endTargetAt,
  hasBand,
  isSectionNode,
  linkEndAt,
  onResizer,
  outlinePointAt,
  type DrawnEnd,
  type HitNode,
  type PublishedEnd,
} from '../../lib/ringHit';
import { isFoldId } from '../../lib/bundles';
import { createLink } from '../../lib/createLink';
import { beginEndDrag, drawnUnder, nameUnder, releaseEnd, useLinkGesture } from './endDrag';
import { setPointed } from './traced';

/** A link being drawn. */
interface Ghost {
  from: string;
  start: Pt;
  to: Pt;
  /** Where the far end will stay, when it is let go on a point that keeps it. */
  placed: Pt | null;
}

/** At most this many selected devices show a band of their own. */
const SELECTED_BANDS = 8;

/** The band along one shape's outline at zoom `k`: the stroke is the band,
 *  so its middle sits between how far the band reaches inside the outline
 *  and how far outside. Its width is worked out here: a stroke set not to
 *  scale scales all the same, drawn and pressed, with what the canvas around
 *  the drawing is scaled by, and at a third of the size the band was a
 *  third as wide. */
function BandShape({ s, k, className, id, onPointerDown, title }: {
  s: Shape;
  k: number;
  className: string;
  id: string;
  onPointerDown?: (e: React.PointerEvent<SVGElement>) => void;
  title?: string;
}) {
  const reach = bandReach(s, k);
  const inset = (reach.inner - reach.outer) / 2;
  const common = { className, style: { strokeWidth: reach.inner + reach.outer }, 'data-node': id, onPointerDown, children: title ? <title>{title}</title> : undefined };
  const cx = s.x + s.w / 2;
  const cy = s.y + s.h / 2;
  if (s.round) {
    return <ellipse {...common} cx={cx} cy={cy} rx={Math.max(1, s.w / 2 + RING_GAP - inset)} ry={Math.max(1, s.h / 2 + RING_GAP - inset)} />;
  }
  const outline = s.outline ?? 'box';
  if (outline === 'ellipse') return <ellipse {...common} cx={cx} cy={cy} rx={Math.max(1, s.w / 2 - inset)} ry={Math.max(1, s.h / 2 - inset)} />;
  if (outline === 'diamond') {
    // Its box turned about its middle, as it is drawn and as links meet it:
    // the tips reach out of the box.
    const hw = Math.max(1, s.w / 2 - inset);
    const hh = Math.max(1, s.h / 2 - inset);
    return <rect {...common} x={cx - hw} y={cy - hh} width={2 * hw} height={2 * hh} transform={`rotate(45 ${cx} ${cy})`} />;
  }
  if (outline === 'cloud') {
    return <polygon {...common} points={cloudOutline(s, inset).map((p) => `${p.x},${p.y}`).join(' ')} />;
  }
  const w = Math.max(1, s.w - 2 * inset);
  const h = Math.max(1, s.h - 2 * inset);
  const r = outline === 'rounded' ? Math.max(0, ROUNDED_RADIUS - inset) : 0;
  return <rect {...common} x={s.x + inset} y={s.y + inset} width={w} height={h} rx={r} />;
}

const zoomOf = (s: ReactFlowState) => s.transform[2];
const still = () => 1;

/** The selected devices of a page that show a band, and where each stands,
 *  as one string. Worked out once for each list of devices: every write to
 *  the store asks, and most leave the page's devices as they were. */
const selectedBandsOf = steadyFrom<TopoNode, string>((nodes) => {
  const ids: string[] = [];
  for (const n of nodes) {
    if (!n.selected || !hasBand(n)) continue;
    ids.push(`${n.id}\t${n.position.x}\t${n.position.y}\t${n.width ?? ''}\t${n.height ?? ''}`);
    if (ids.length > SELECTED_BANDS) return '';
  }
  return ids.join('\n');
}, (a, b) => a === b);

export const LinkBands = memo(function LinkBands({ nodeStyle, lookOnly = false }: {
  nodeStyle: 'glyph' | 'card';
  /** Where the page is shown and not worked on: the device under the
   *  pointer is still told to the port chips that wait for it, and no band,
   *  grip or line is drawn. */
  lookOnly?: boolean;
}) {
  const rf = useReactFlow();
  const flowStore = useStoreApi();
  const shapeOf = useMemo(() => canvasShapeOf(nodeStyle) as (n: HitNode) => Shape, [nodeStyle]);
  const [hover, setHover] = useState<string | null>(null);
  const [ghost, setGhost] = useState<Ghost | null>(null);
  // The device under the pointer, for what waits to be pointed at: the
  // port chips shown on hover.
  useEffect(() => {
    setPointed(ghost ? null : hover);
  }, [hover, ghost]);
  useEffect(() => () => setPointed(null), []);
  // The band stands aside where something that comes before it is.
  const [yielding, setYielding] = useState(false);
  const live = hover !== null || ghost !== null;
  // The selected devices that show a band, a few, never a page's worth, and
  // where each stands: a band is drawn again when its device is moved (a
  // drop, a nudge, an arrange), not left where the device was.
  const selectedKey = useStore((s) => selectedBandsOf(activePage(s.doc).nodes));
  // The zoom is read only while a band is drawn, so a zoom with nothing
  // under the pointer and nothing selected renders nothing here.
  const zoom = useFlowStore(live || selectedKey ? zoomOf : still);
  // A band marks a device at rest. While a drag is in flight the document
  // still has the devices where they were, so none is drawn until the drop.
  const dragging = useDragOverlay((s) => s.moved !== null);

  // Said on the canvas while a link is drawn or an end moved: what is
  // written under a device is the device then (`nameUnder`).
  useEffect(() => {
    const dom = flowStore.getState().domNode;
    if (!dom) return;
    const say = (g: { active: boolean }) => dom.toggleAttribute('data-linking', g.active);
    const stop = useLinkGesture.subscribe(say);
    return () => {
      stop();
      dom.removeAttribute('data-linking');
    };
  }, [flowStore]);

  const nodesNow = useCallback(() => flowStore.getState().nodes as TopoNode[], [flowStore]);

  /** The ends of a link selected on its own, which have grips of their own. */
  const selectedEnds = useCallback((): PublishedEnd[] => {
    const chosen = flowStore.getState().edges.filter((x) => x.selected);
    if (chosen.length !== 1 || isFoldId(chosen[0]!.id)) return [];
    const lay = linkLayoutOf(chosen[0]!.id);
    return lay
      ? [
          { edgeId: chosen[0]!.id, which: 'source', x: lay.s.x, y: lay.s.y },
          { edgeId: chosen[0]!.id, which: 'target', x: lay.t.x, y: lay.t.y },
        ]
      : [];
  }, [flowStore]);
  /** Every link end drawn at a device, as the layout published it. */
  const deviceEnds = useCallback(
    (id: string): PublishedEnd[] => {
      const out: PublishedEnd[] = [];
      for (const e of flowStore.getState().edges) {
        if (e.source !== id && e.target !== id) continue;
        if (e.source === e.target || isFoldId(e.id)) continue;
        const lay = linkLayoutOf(e.id);
        if (!lay) continue;
        if (e.source === id) out.push({ edgeId: e.id, which: 'source', x: lay.s.x, y: lay.s.y });
        else out.push({ edgeId: e.id, which: 'target', x: lay.t.x, y: lay.t.y });
      }
      return out;
    },
    [flowStore],
  );
  /** The link ends a press on device `id`'s band can take hold of. */
  const endsAt = useCallback((id: string): PublishedEnd[] => [...deviceEnds(id), ...selectedEnds()], [deviceEnds, selectedEnds]);

  // Which device the pointer is on, worked out once a frame from where it
  // is. A press that is moving something else, a pan, or a drag, hides the
  // band; a link being drawn keeps it following the pointer.
  useEffect(() => {
    const dom = flowStore.getState().domNode;
    if (!dom) return;
    let frame = 0;
    let last: PointerEvent | null = null;
    const run = () => {
      frame = 0;
      const ev = last;
      if (!ev) return;
      const drawing = useLinkGesture.getState().active;
      if ((ev.buttons !== 0 && !drawing) || dom.hasAttribute('data-moving')) {
        setHover(null);
        return;
      }
      const k = flowStore.getState().transform[2];
      const f = rf.screenToFlowPosition({ x: ev.clientX, y: ev.clientY });
      const nodes = nodesNow();
      const dev = bandDeviceAt(nodes, f, k, shapeOf);
      setHover(dev?.id ?? null);
      // A selected device's resize corners and edges come before the band,
      // and so does the grip of a link selected on its own: the band stands
      // aside where they are.
      {
        let yieldHere = false;
        if (dev && !drawing) {
          const locked = Boolean((dev.data as { locked?: boolean }).locked);
          if (dev.selected && !locked && onResizer(shapeOf(dev), f, k)) yieldHere = true;
          if (!yieldHere && linkEndAt(selectedEnds(), f, k)) yieldHere = true;
        }
        setYielding(yieldHere);
      }
    };
    const onMove = (ev: PointerEvent) => {
      last = ev;
      if (!frame) frame = requestAnimationFrame(run);
    };
    const onLeave = () => {
      last = null;
      if (!useLinkGesture.getState().active) setHover(null);
    };
    dom.addEventListener('pointermove', onMove, { passive: true });
    dom.addEventListener('pointerleave', onLeave);
    return () => {
      dom.removeEventListener('pointermove', onMove);
      dom.removeEventListener('pointerleave', onLeave);
      if (frame) cancelAnimationFrame(frame);
    };
  }, [flowStore, rf, shapeOf, nodesNow, selectedEnds]);

  /** A press on the band: a new link from that point of the outline. With
   *  `resume`, the press began as something else and has already moved: the
   *  link is drawn on from where the pointer is now. */
  const startLink = useCallback(
    (id: string, e: { clientX: number; clientY: number }, resume?: PointerEvent) => {
      const from = nodesNow().find((n) => n.id === id);
      if (!from) return;
      const f = rf.screenToFlowPosition({ x: e.clientX, y: e.clientY });
      const start = outlinePointAt(from, shapeOf(from), f);
      const sx = e.clientX;
      const sy = e.clientY;
      let moved = false;
      let latest: Ghost = { from: id, start: start.at, to: start.at, placed: null };
      // The device the link would go to, and its two ends, were it let go now.
      let made: { to: string; source: DrawnEnd; target: DrawnEnd } | null = null;
      setGhost(latest);
      useLinkGesture.getState().set(true);
      const move = (ev: PointerEvent) => {
        if (!moved && Math.hypot(ev.clientX - sx, ev.clientY - sy) < 3) return;
        moved = true;
        const p = rf.screenToFlowPosition({ x: ev.clientX, y: ev.clientY });
        const zk = flowStore.getState().transform[2];
        const nodes = nodesNow();
        const self = nodes.find((n) => n.id === id);
        // On a device's band, in its body, or on what is painted as part of
        // it, its name: all of them are that device. A section is joined
        // only at its edge.
        const byName = nameUnder(ev.clientX, ev.clientY);
        const onName = byName && byName !== id ? nodes.find((n) => n.id === byName) : undefined;
        const hit = onName ? null : endTargetAt(nodes.filter((n) => n.id !== id), p, { zoom: zk, shapeOf, drawing: true });
        const painted = () => {
          const under = drawnUnder(ev.clientX, ev.clientY);
          const n = under ? nodes.find((x) => x.id === under) : undefined;
          return n && !isSectionNode(n) ? n : undefined;
        };
        const over = onName ?? (hit ? nodes.find((n) => n.id === hit.nodeId) : (bodyAt(nodes, p, shapeOf) ?? painted()));
        if (self && over && over.id !== id) {
          const ends = drawnLinkEnds(shapeOf(self), start, shapeOf(over), hit);
          made = { to: over.id, ...ends };
          latest = { ...latest, start: ends.source.at, to: ends.target.at, placed: ends.target.anchor ? ends.target.at : null };
        } else {
          made = null;
          latest = { ...latest, start: start.at, to: p, placed: null };
        }
        setGhost(latest);
      };
      let stopKeys = () => {};
      const finish = () => {
        stopKeys();
        setGhost(null);
        setHover(null);
        useLinkGesture.getState().set(false);
      };
      const up = () => {
        finish();
        // A press that never moved is a click on the device.
        if (!moved) {
          useStore.getState().selectOnly(id, null);
          return;
        }
        if (made) createLink({ id, anchor: made.source.anchor }, { id: made.to, anchor: made.target.anchor });
      };
      const cancel = followPointer(window, move, up, finish);
      const onKey = (ev: KeyboardEvent) => {
        if (ev.key !== 'Escape') return;
        ev.stopPropagation();
        ev.preventDefault();
        cancel();
      };
      window.addEventListener('keydown', onKey, true);
      stopKeys = () => window.removeEventListener('keydown', onKey, true);
      if (resume) {
        moved = true;
        move(resume);
      }
    },
    [flowStore, nodesNow, rf, shapeOf],
  );

  const press = useCallback(
    (e: React.PointerEvent<SVGElement>) => {
      if (e.button !== 0) return;
      const el = e.currentTarget as SVGElement;
      const id = el.getAttribute('data-node');
      if (!id) return;
      const k = flowStore.getState().transform[2];
      const f = rf.screenToFlowPosition({ x: e.clientX, y: e.clientY });
      const dev = nodesNow().find((n) => n.id === id);
      const locked = Boolean((dev?.data as { locked?: boolean } | undefined)?.locked);
      const end = linkEndAt(endsAt(id), f, k);
      const gesture = bandGesture({ resizer: Boolean(dev?.selected && !locked && onResizer(shapeOf(dev), f, k)), end: end !== null, alt: e.altKey });
      e.stopPropagation();
      e.preventDefault();
      if (gesture === 'resize') {
        // The resizer is under the band: the press is handed to it, as the
        // mouse press its drag listens for.
        el.style.pointerEvents = 'none';
        const under = document.elementFromPoint(e.clientX, e.clientY);
        el.style.pointerEvents = '';
        under?.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, view: window, clientX: e.clientX, clientY: e.clientY, screenX: e.screenX, screenY: e.screenY, button: 0, buttons: 1 }));
        return;
      }
      if (gesture === 'end' && end) {
        setHover(null);
        // A selected link's end is taken as by its own handle, and goes
        // where it is put. Any other is slid round this device only: taken
        // away from it, the drag is a new link from the point pressed.
        const chosen = selectedEnds().some((s) => s.edgeId === end.edgeId);
        const at = { clientX: e.clientX, clientY: e.clientY };
        beginEndDrag(end.edgeId, end.which, e, chosen ? undefined : { leaves: (ev) => startLink(id, at, ev) });
        return;
      }
      startLink(id, e);
    },
    [startLink, endsAt, selectedEnds, flowStore, rf, nodesNow, shapeOf],
  );

  /** A double-click on an end's grip puts that end back on automatic; the
   *  other end, if placed, stays where it was. */
  const release = useCallback((e: React.MouseEvent<SVGElement>) => {
    e.stopPropagation();
    const el = e.currentTarget as SVGElement;
    const edgeId = el.getAttribute('data-edge');
    const which = el.getAttribute('data-end');
    if (!edgeId || (which !== 'source' && which !== 'target')) return;
    releaseEnd(edgeId, which);
  }, []);

  const nodes = live || selectedKey ? nodesNow() : [];
  const byId = (id: string) => nodes.find((n) => n.id === id);
  const k = Math.max(0.01, zoom);
  const selected = selectedKey && !dragging ? selectedKey.split('\n').map((l) => l.split('\t')[0]!) : [];
  // Where a selected device stands is the document's: the canvas's own
  // copy can still be a frame behind a move.
  const page = selected.length > 0 ? activePage(useStore.getState().doc).nodes : [];
  const atRest = (id: string): TopoNode | undefined => {
    const n = byId(id);
    const d = page.find((x) => x.id === id);
    return n && d ? { ...n, position: d.position, width: d.width, height: d.height } : n;
  };
  const hovered = hover ? byId(hover) : undefined;
  const from = ghost ? byId(ghost.from) : undefined;
  const grips = hovered && !ghost ? deviceEnds(hovered.id) : [];
  if (lookOnly || (!hovered && !ghost && selected.length === 0)) return null;
  return (
    <ViewportPortal>
      {/* One pixel, not none: an <svg> 0 wide or 0 high is not rendered at
          all, overflow or not, and the band, the grips and the line that
          follows the pointer were in the document but never painted. */}
      <svg className="cv-link-bands" data-yield={yielding ? '' : undefined} width="1" height="1" overflow="visible" aria-hidden>
        {selected
          .filter((id) => id !== hover)
          .map((id) => {
            const n = atRest(id);
            return n ? <BandShape key={id} s={shapeOf(n)} k={k} id={id} className="cv-link-band is-selected" /> : null;
          })}
        {from && from.id !== hover && <BandShape s={shapeOf(from)} k={k} id={from.id} className="cv-link-band is-from" />}
        {hovered && (
          <BandShape
            s={shapeOf(hovered)}
            k={k}
            id={hovered.id}
            className={`cv-link-band${ghost ? '' : ' is-live'}`}
            onPointerDown={ghost ? undefined : press}
            title={ghost ? undefined : t('canvas.bandHint')}
          />
        )}
        {hovered && !ghost &&
          grips.map((g) => (
            <circle
              key={`${g.edgeId}:${g.which}`}
              className="cv-link-grip"
              data-node={hovered.id}
              data-edge={g.edgeId}
              data-end={g.which}
              cx={g.x}
              cy={g.y}
              r={4.5 / k}
              style={{ strokeWidth: 1.5 / k }}
              onPointerDown={press}
              onDoubleClick={release}
            >
              <title>{t('canvas.gripHint')}</title>
            </circle>
          ))}
        {ghost && <line className="cv-link-ghost" x1={ghost.start.x} y1={ghost.start.y} x2={ghost.to.x} y2={ghost.to.y} style={{ strokeWidth: 2 / k, strokeDasharray: `${6 / k} ${4 / k}` }} />}
      </svg>
      {ghost?.placed && (
        <div
          className="cv-connection-snap cv-link-snap"
          aria-hidden
          style={{ transform: `translate(-50%, -50%) translate(${ghost.placed.x}px, ${ghost.placed.y}px)` }}
        />
      )}
    </ViewportPortal>
  );
});
