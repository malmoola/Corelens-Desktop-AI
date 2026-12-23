/**
 * The ring band: where a new link is drawn from.
 *
 * A device under the pointer shows a band along its outline, the ring round
 * a glyph or the edge of a box, of the same width on screen at every zoom. A
 * press anywhere on it starts a link from that point, a line follows the
 * pointer, and the link is made where it is let go: on another device's band
 * its end is placed there, on a device's middle it is left for the layout to
 * place, and on empty canvas, or with Escape, nothing is made.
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
import { CLOUD_PATH, RING_GAP, ROUNDED_RADIUS, canvasShapeOf, type Pt, type Shape } from '../../lib/linkLayout';
import { linkLayoutOf } from '../../state/linkLayoutStore';
import { useDragOverlay } from '../../state/dragOverlay';
import {
  BAND_INNER,
  BAND_OUTER,
  bandDeviceAt,
  bandGesture,
  bodyAt,
  endTargetAt,
  hasBand,
  linkEndAt,
  onResizer,
  outlinePointAt,
  type EndTarget,
  type HitNode,
  type PublishedEnd,
} from '../../lib/ringHit';
import { isFoldId } from '../../lib/bundles';
import { createLink } from '../../lib/createLink';
import { beginEndDrag, useLinkGesture } from './endDrag';

/** A link being drawn. */
interface Ghost {
  from: string;
  start: Pt;
  to: Pt;
  target: EndTarget | null;
}

/** At most this many selected devices show a band of their own. */
const SELECTED_BANDS = 8;

/** The band along one shape's outline, `inset` inside it: the stroke is the
 *  band, so its middle sits between the band's inner and outer reach. */
function BandShape({ s, inset, className, id, onPointerDown, title }: {
  s: Shape;
  inset: number;
  className: string;
  id: string;
  onPointerDown?: (e: React.PointerEvent<SVGElement>) => void;
  title?: string;
}) {
  const common = { className, 'data-node': id, onPointerDown, children: title ? <title>{title}</title> : undefined };
  const cx = s.x + s.w / 2;
  const cy = s.y + s.h / 2;
  if (s.round) {
    return <ellipse {...common} cx={cx} cy={cy} rx={Math.max(1, s.w / 2 + RING_GAP - inset)} ry={Math.max(1, s.h / 2 + RING_GAP - inset)} />;
  }
  const outline = s.outline ?? 'box';
  if (outline === 'ellipse') return <ellipse {...common} cx={cx} cy={cy} rx={Math.max(1, s.w / 2 - inset)} ry={Math.max(1, s.h / 2 - inset)} />;
  if (outline === 'diamond') {
    const hw = Math.max(1, s.w / 2 - inset);
    const hh = Math.max(1, s.h / 2 - inset);
    return <polygon {...common} points={`${cx},${cy - hh} ${cx + hw},${cy} ${cx},${cy + hh} ${cx - hw},${cy}`} />;
  }
  if (outline === 'cloud') {
    return <path {...common} d={CLOUD_PATH} transform={`translate(${s.x} ${s.y}) scale(${s.w / 200} ${s.h / 100})`} />;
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

export const LinkBands = memo(function LinkBands({ nodeStyle }: { nodeStyle: 'glyph' | 'card' }) {
  const rf = useReactFlow();
  const flowStore = useStoreApi();
  const shapeOf = useMemo(() => canvasShapeOf(nodeStyle) as (n: HitNode) => Shape, [nodeStyle]);
  const [hover, setHover] = useState<string | null>(null);
  const [ghost, setGhost] = useState<Ghost | null>(null);
  // The band stands aside where something that comes before it is.
  const [yielding, setYielding] = useState(false);
  // The zoom is read only while a band is drawn, so a zoom with nothing
  // under the pointer renders nothing here.
  const live = hover !== null || ghost !== null;
  const zoom = useFlowStore(live ? zoomOf : still);
  // The selected devices that show a band, a few, never a page's worth, and
  // where each stands: a band is drawn again when its device is moved (a
  // drop, a nudge, an arrange), not left where the device was.
  const selectedKey = useStore((s) => selectedBandsOf(activePage(s.doc).nodes));
  // A band marks a device at rest. While a drag is in flight the document
  // still has the devices where they were, so none is drawn until the drop.
  const dragging = useDragOverlay((s) => s.moved !== null);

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

  /** A press on the band: a new link from that point of the outline. */
  const startLink = useCallback(
    (id: string, e: React.PointerEvent) => {
      const k = flowStore.getState().transform[2];
      const from = nodesNow().find((n) => n.id === id);
      if (!from) return;
      const f = rf.screenToFlowPosition({ x: e.clientX, y: e.clientY });
      const start = outlinePointAt(from, shapeOf(from), f, k);
      const sx = e.clientX;
      const sy = e.clientY;
      let moved = false;
      let latest: Ghost = { from: id, start: start.at, to: start.at, target: null };
      let body: string | null = null;
      setGhost(latest);
      useLinkGesture.getState().set(true);
      const move = (ev: PointerEvent) => {
        if (!moved && Math.hypot(ev.clientX - sx, ev.clientY - sy) < 3) return;
        moved = true;
        const p = rf.screenToFlowPosition({ x: ev.clientX, y: ev.clientY });
        const zk = flowStore.getState().transform[2];
        const nodes = nodesNow();
        const target = endTargetAt(nodes.filter((n) => n.id !== id), p, { zoom: zk, shapeOf, outlineBand: BAND_INNER });
        body = target ? null : (bodyAt(nodes, p, shapeOf)?.id ?? null);
        latest = { ...latest, to: target ? target.at : p, target };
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
        const fromEnd = { id, anchor: start.anchor, ...(start.port ? { port: start.port.name } : {}) };
        const tg = latest.target;
        if (tg) createLink(fromEnd, { id: tg.nodeId, anchor: tg.anchor, ...(tg.port ? { port: tg.port.name } : {}) });
        else if (body) createLink(fromEnd, { id: body });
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
        beginEndDrag(end.edgeId, end.which, e);
        return;
      }
      startLink(id, e);
    },
    [startLink, endsAt, flowStore, rf, nodesNow, shapeOf],
  );

  /** A double-click on an end's grip puts that end back on automatic; the
   *  other end, if placed, stays where it was. */
  const release = useCallback((e: React.MouseEvent<SVGElement>) => {
    e.stopPropagation();
    const el = e.currentTarget as SVGElement;
    const edgeId = el.getAttribute('data-edge');
    const which = el.getAttribute('data-end');
    if (!edgeId || (which !== 'source' && which !== 'target')) return;
    const store = useStore.getState();
    const link = activePage(store.doc).edges.find((x) => x.id === edgeId);
    if (!link) return;
    const other = which === 'source' ? link.data?.targetAnchor : link.data?.sourceAnchor;
    store.commit();
    store.updateEdgeData(edgeId, which === 'source'
      ? { sourceAnchor: undefined, pinnedSides: other ? true : undefined }
      : { targetAnchor: undefined, pinnedSides: other ? true : undefined });
  }, []);

  const nodes = live || selectedKey ? nodesNow() : [];
  const byId = (id: string) => nodes.find((n) => n.id === id);
  const k = Math.max(0.01, zoom);
  // The stroke is the band: its middle sits between how far it reaches
  // inside the outline and how far outside.
  const inset = (BAND_INNER - BAND_OUTER) / 2 / k;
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
  if (!hovered && !ghost && selected.length === 0) return null;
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
            return n ? <BandShape key={id} s={shapeOf(n)} inset={inset} id={id} className="cv-link-band is-selected" /> : null;
          })}
        {from && from.id !== hover && <BandShape s={shapeOf(from)} inset={inset} id={from.id} className="cv-link-band is-from" />}
        {hovered && (
          <BandShape
            s={shapeOf(hovered)}
            inset={inset}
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
              onPointerDown={press}
              onDoubleClick={release}
            >
              <title>{t('canvas.gripHint')}</title>
            </circle>
          ))}
        {ghost && <line className="cv-link-ghost" x1={ghost.start.x} y1={ghost.start.y} x2={ghost.to.x} y2={ghost.to.y} />}
      </svg>
      {ghost?.target && (
        <div
          className="cv-connection-snap cv-link-snap"
          aria-hidden
          style={{ transform: `translate(-50%, -50%) translate(${ghost.target.at.x}px, ${ghost.target.at.y}px)` }}
        >
          {ghost.target.port && <span className="cv-connection-snap-name">{ghost.target.port.name}</span>}
        </div>
      )}
    </ViewportPortal>
  );
});
