/**
 * The chips over folded fans and folded sites, and the breadcrumb that says
 * where in the estate the view is.
 *
 * A chip is drawn in screen space — 22 px however far out the diagram is —
 * because it exists for the far view, where the fan it stands for would be
 * dust. It sits under the device holding the fan and says what is inside
 * and the worst of it: "12 access · 2 down". Where two would lie over each
 * other each finds the nearest free place, tied to its device by a line
 * (lib/chipPlaces.ts). Clicking it opens the fan and
 * brings the view to it; the breadcrumb then names the way back.
 */
import { memo, useLayoutEffect, useMemo, useRef } from 'react';
import { useStoreApi } from '@xyflow/react';

import { t } from '../i18n';
import { placeChips, type ChipBox } from '../lib/chipPlaces';
import { chipSummary } from '../lib/clusters';
import { activePage } from '../lib/pages';
import { checkedIds } from '../lib/deviceKind';
import { setFitHead } from '../lib/fitRoom';
import { setCrumbRoom } from '../state/crumbRoom';
import { useDragOverlay } from '../state/dragOverlay';
import { useRuntimeSlowly, useStore, type TopoNode } from '../state/store';
import type { HealthStatus } from '../types/domain';

export interface ChipSpec {
  /** The holder's node id, or a folded site's stand-in id. */
  id: string;
  kind: 'branch' | 'site';
  /** The node the chip sits under, as drawn. */
  node: TopoNode;
  /** What is folded away behind it: devices, and the shapes and notes among them. */
  held: TopoNode[];
  /** A folded site's name. */
  label?: string;
}

/** Past this many chips each casts a hard edge of shadow and not a soft
 *  one (styles.css): a blurred shadow is painted again for every chip on
 *  every step of a zoom, and where the engine paints on the processor a
 *  few hundred of them were most of the frame. */
const MANY_CHIPS = 40;

/** How long a zoom rests before the chips make room for each other again. */
const PLACE_MS = 120;

/** The middle of a device's foot, which its chip hangs from. */
function footOf(n: TopoNode): { x: number; y: number } {
  return { x: n.position.x + (n.width ?? n.measured?.width ?? 76) / 2, y: n.position.y + (n.height ?? n.measured?.height ?? 76) };
}

export const ClusterChips = memo(function ClusterChips({ chips, onOpen, onSelect }: {
  chips: ChipSpec[];
  onOpen: (chip: ChipSpec) => void;
  /** Ctrl or Command and a click: what is behind it, as it is. */
  onSelect: (id: string) => void;
}) {
  const flow = useStoreApi();
  const layer = useRef<HTMLDivElement>(null);
  // A chip's health is its devices' health, which the runtime changes, and
  // the probes the document gives them (all of a device's turned off reads
  // as disabled while nothing runs).
  const runtime = useRuntimeSlowly();
  const session = useStore((s) => s.session.state);
  const probes = useStore((s) => s.doc.probes);
  const moved = useDragOverlay((s) => s.moved);
  // What a list (Monitored objects, a register) chose is named and not
  // marked: behind a chip it is seen nowhere else, so its chip shows it.
  const named = useStore((s) => s.selectedNodeId);
  // A link with an end behind a chip is not drawn either.
  const ends = useStore((s) => {
    const e = s.selectedEdgeId ? activePage(s.doc).edges.find((x) => x.id === s.selectedEdgeId) : undefined;
    return e ? `${e.source}\n${e.target}` : '';
  });
  // What each chip says, worked out when what it holds or its health
  // changes: not for every frame the view moves in.
  const sums = useMemo(() => {
    void runtime;
    void session;
    const checked = checkedIds(probes);
    const statusOf = (id: string): HealthStatus => useStore.getState().nodeStatus(id);
    return new Map(chips.map((c) => [c.id, chipSummary(c.held, statusOf, checked)]));
  }, [chips, runtime, session, probes]);
  // The chips keep their size on screen and follow the drawing: each is
  // placed by the zoom times its place on the page, and the layer they are
  // in is moved by the pan. Both are written to the layer as the view
  // moves, so a pan or a zoom changes one element's style and no chip is
  // rendered again for it. With a few hundred chips on a page of
  // thousands, rendering each of them on every frame was most of what a
  // frame took far out.
  useLayoutEffect(() => {
    const el = layer.current;
    if (!el) return;
    const place = () => {
      const [x, y, zoom] = flow.getState().transform;
      el.style.transform = `translate(${x}px, ${y}px)`;
      el.style.setProperty('--cv-chip-zoom', String(zoom));
    };
    place();
    return flow.subscribe((s, prev) => {
      if (s.transform !== prev.transform) place();
    });
  }, [flow]);
  // Each chip where it can be read: worked out as they are drawn and again
  // where a zoom comes to rest, not on the frames of one. Not while a
  // device is dragged: its chip goes with it, and is placed where it lands.
  const dragging = moved !== null;
  useLayoutEffect(() => {
    if (dragging) return;
    const el = layer.current;
    if (!el) return;
    let timer: number | undefined;
    let placedAt = NaN;
    const place = () => {
      const zoom = flow.getState().transform[2];
      placedAt = zoom;
      const els = [...el.querySelectorAll<HTMLElement>('.cv-cluster-chip')];
      const ties = [...el.querySelectorAll<HTMLElement>('.cv-cluster-tie')];
      const boxes: ChipBox[] = [];
      // Each at its full size, then everything read before anything is
      // written.
      for (const e of els) delete e.dataset.tight;
      const height = els[0]?.offsetHeight ?? 0;
      els.forEach((e, i) => {
        const c = chips[i];
        if (!c) return;
        const { x, y } = footOf(c.node);
        boxes.push({ id: c.id, x: x * zoom, y: y * zoom, w: e.offsetWidth, worst: sums.get(c.id)!.worst });
      });
      const { shifts, tight } = placeChips(boxes, height);
      boxes.forEach((b, i) => {
        const s = shifts.get(b.id);
        els[i]!.style.setProperty('--cv-chip-dx', `${s?.dx ?? 0}px`);
        els[i]!.style.setProperty('--cv-chip-dy', `${s?.dy ?? 0}px`);
        if (tight.has(b.id)) els[i]!.dataset.tight = '';
        const tie = ties[i]!;
        if (!s) {
          delete tie.dataset.moved;
          return;
        }
        // From the foot of its device to the middle of the chip, which
        // covers the end of it.
        const to = { x: s.dx, y: s.dy + 4 + height / 2 };
        tie.dataset.moved = '';
        tie.style.setProperty('--cv-tie-w', `${Math.hypot(to.x, to.y)}px`);
        tie.style.setProperty('--cv-tie-r', `${Math.atan2(to.y, to.x)}rad`);
      });
    };
    place();
    const unsubscribe = flow.subscribe((s) => {
      if (s.transform[2] === placedAt) return;
      window.clearTimeout(timer);
      timer = window.setTimeout(place, PLACE_MS);
    });
    return () => {
      window.clearTimeout(timer);
      unsubscribe();
    };
  }, [flow, chips, sums, dragging]);
  return (
    <div className="cv-cluster-chips" data-region="cluster-chips">
      <div className="cv-cluster-layer" ref={layer} data-many={chips.length > MANY_CHIPS ? '' : undefined}>
        {chips.map((c) => {
          const foot = footOf(moved?.get(c.node.id) ?? c.node);
          return <i key={c.id} className="cv-cluster-tie" aria-hidden="true" style={{ '--cv-chip-x': `${foot.x}px`, '--cv-chip-y': `${foot.y}px` } as React.CSSProperties} />;
        })}
        {chips.map((c) => {
          const foot = footOf(moved?.get(c.node.id) ?? c.node);
          const sum = sums.get(c.id)!;
          // What of it is selected: all of it shows as the chip's own mark,
          // some of it is counted as well.
          const chosen = c.held.reduce((k, h) => k + (h.selected || h.id === named ? 1 : 0), 0);
          const link = ends !== '' && c.held.some((h) => ends.split('\n').includes(h.id));
          const text = [
            c.kind === 'site' ? c.label : '',
            sum.text,
            chosen > 0 && chosen < c.held.length ? t('cluster.someSelected', { count: chosen }) : '',
          ].filter(Boolean).join(' · ');
          return (
            <button
              key={c.id}
              type="button"
              className={`cv-cluster-chip is-${sum.worst}${chosen > 0 || link ? ' is-chosen' : ''}`}
              style={{ '--cv-chip-x': `${foot.x}px`, '--cv-chip-y': `${foot.y}px` } as React.CSSProperties}
              data-region="cluster-chip"
              data-id={c.id}
              data-worst={sum.worst}
              title={`${text}\n${t('cluster.openHint')}`}
              onClick={(e) => {
                e.stopPropagation();
                if (e.ctrlKey || e.metaKey || e.shiftKey) onSelect(c.id);
                else onOpen(c);
              }}
            >
              <span className="cv-cluster-dot" aria-hidden="true" />
              {text}
              {chosen === c.held.length && chosen > 0 && <span className="cv-sr">{t('cluster.allSelected')}</span>}
            </button>
          );
        })}
      </div>
    </div>
  );
});

export interface Crumb {
  id: string;
  label: string;
}

/**
 * "Diagram › Branch 2 › dist-2": the root, then each chip opened on the
 * way in. Each crumb goes back to its level, folding what was opened after
 * it; after the trail, how much is folded and a way to open all of it.
 */
export const CanvasCrumbs = memo(function CanvasCrumbs({
  trail,
  fans,
  sites,
  hidden,
  onBack,
  onExpandAll,
}: {
  trail: Crumb[];
  fans: number;
  sites: number;
  hidden: number;
  onBack: (index: number) => void;
  onExpandAll: () => void;
}) {
  const summary = [
    fans > 0 ? t('plural.fanFolded', { count: fans }) : '',
    sites > 0 ? t('plural.siteFolded', { count: sites }) : '',
    hidden > 0 ? t('cluster.hidden', { devices: t('plural.device', { count: hidden }) }) : '',
  ].filter(Boolean);
  // How far down it reaches, told to the legend, which stands under it.
  const bar = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const el = bar.current;
    if (!el) return;
    // And to a fit of the page, which leaves it its corner.
    const say = () => {
      setCrumbRoom(el.offsetHeight);
      setFitHead(el.offsetTop + el.offsetHeight);
    };
    say();
    const sized = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(say);
    sized?.observe(el);
    return () => {
      sized?.disconnect();
      setCrumbRoom(0);
      setFitHead(0);
    };
  }, []);
  return (
    <nav ref={bar} className="cv-canvas-crumbs" aria-label={t('cluster.crumbs')} data-region="canvas-crumbs">
      <button type="button" className={trail.length === 0 ? 'is-current' : ''} onClick={() => onBack(-1)}>
        {t('cluster.crumbRoot')}
      </button>
      {trail.map((c, i) => (
        <span key={c.id} className="cv-crumb">
          <span className="cv-crumb-sep" aria-hidden="true">›</span>
          <button type="button" title={c.label} className={i === trail.length - 1 ? 'is-current' : ''} onClick={() => onBack(i)}>
            {c.label}
          </button>
        </span>
      ))}
      {summary.length > 0 && <span className="cv-crumb-summary">{summary.join(' · ')}</span>}
      {(fans > 0 || sites > 0) && (
        <button type="button" className="cv-link-btn" data-region="expand-all" onClick={onExpandAll}>
          {t('cluster.expandAll')}
        </button>
      )}
    </nav>
  );
});
