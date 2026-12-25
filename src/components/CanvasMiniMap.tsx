/**
 * The overview of a large page, drawn on a canvas.
 *
 * React Flow's own minimap is a rectangle element per device, each drawn
 * again by React whenever the view moves past the page's edge and painted
 * again by the browser on every frame of a pan: at five thousand devices it
 * was a fifth of each frame, zoomed in on fifteen of them. It also draws
 * only what React Flow holds, and of a page drawn from far out
 * (lib/farView.ts) React Flow holds nothing. This one draws the page's
 * devices once into a picture of its own, and each frame lays the picture
 * and the window's outline over it.
 *
 * It works as the other does: a drag on it moves the view, a click centres
 * the view where it fell, the wheel zooms.
 */
import { memo, useEffect, useLayoutEffect, useRef } from 'react';
import { Panel, useReactFlow, useStore as useFlowStore, useStoreApi } from '@xyflow/react';

import { t } from '../i18n';
import { useDragOverlay } from '../state/dragOverlay';
import { pageBounds, pageHealthKey } from '../state/chromeSelectors';
import { useStore, type TopoNode } from '../state/store';
import { canvasPalette, statusColors, type Ground } from '../theme';
import { isContainer } from '../lib/deviceKind';
import { overviewColour } from '../lib/overview';
import type { HealthStatus } from '../types/domain';

/** The overview's size where the canvas has room for it. */
const WIDTH = 200;
const HEIGHT = 150;
export const OVERVIEW = { width: WIDTH, height: HEIGHT };
/** The most of the canvas it may take, across and down, and the least of
 *  its own size it shrinks to. */
const MOST_ACROSS = 0.25;
const MOST_DOWN = 0.22;
const LEAST = 0.4;
/** Room round the page inside the overview, in overview pixels: React
 *  Flow's own `offsetScale`. */
const MARGIN = 5;

/**
 * How large the overview is drawn over a canvas pane of this size, as a
 * share of its own 200 by 150: never more than a quarter of the pane's
 * width or a little over a fifth of its height, so it keeps to its corner
 * of a small window or of a pane narrowed by the docks. Rounded to a
 * hundredth, so a pane resized by a pixel does not draw it again.
 */
export function overviewScale(paneWidth: number, paneHeight: number): number {
  if (!paneWidth || !paneHeight) return 1;
  const fit = Math.min(1, (paneWidth * MOST_ACROSS) / WIDTH, (paneHeight * MOST_DOWN) / HEIGHT);
  return Math.round(Math.max(LEAST, fit) * 100) / 100;
}

/** The overview's width and height for the canvas pane it is drawn over,
 *  read from the flow's own store as one number. Both overviews and what
 *  is laid out beside them read it, so none of them is sized apart. */
export function useOverviewSize(): { width: number; height: number } {
  const scale = useFlowStore((s) => overviewScale(s.width, s.height));
  return { width: Math.round(WIDTH * scale), height: Math.round(HEIGHT * scale) };
}

interface Frame {
  x: number;
  y: number;
  /** Page units to one overview pixel. */
  scale: number;
}

/** The part of the page the overview shows: the page's box and the
 *  window's together, centred, with a margin. */
export function overviewFrame(
  page: { x: number; y: number; width: number; height: number } | null,
  view: { x: number; y: number; width: number; height: number },
  width = WIDTH,
  height = HEIGHT,
): Frame {
  const x1 = page ? Math.min(page.x, view.x) : view.x;
  const y1 = page ? Math.min(page.y, view.y) : view.y;
  const x2 = page ? Math.max(page.x + page.width, view.x + view.width) : view.x + view.width;
  const y2 = page ? Math.max(page.y + page.height, view.y + view.height) : view.y + view.height;
  const w = Math.max(1, x2 - x1);
  const h = Math.max(1, y2 - y1);
  const scale = Math.max(w / width, h / height) * (1 + (2 * MARGIN) / Math.min(width, height));
  return { x: x1 - (scale * width - w) / 2, y: y1 - (scale * height - h) / 2, scale };
}

export const CanvasMiniMap = memo(function CanvasMiniMap({ nodes, health, ground, quiet }: { nodes: readonly TopoNode[]; health: boolean; ground: Ground; quiet: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const flow = useStoreApi();
  const rf = useReactFlow();
  const healthKey = useStore((s) => (health ? pageHealthKey(s) : null));
  const bounds = useStore(pageBounds);
  const moved = useDragOverlay((s) => s.moved);
  const { width, height } = useOverviewSize();
  // Whether the window is inside the page's box: while it is, the overview
  // shows the same part of the page however the view moves, and its
  // devices are drawn once.
  const now = useRef({ nodes, health, ground, healthKey, bounds, moved });
  const wake = useRef<() => void>(() => {});
  useLayoutEffect(() => {
    now.current = { nodes, health, ground, healthKey, bounds, moved };
    wake.current();
  }, [nodes, health, ground, healthKey, bounds, moved]);

  useEffect(() => {
    const el = canvas.current;
    const ctx = el?.getContext('2d');
    if (!el || !ctx) return;
    const ratio = window.devicePixelRatio || 1;
    el.width = Math.round(width * ratio);
    el.height = Math.round(height * ratio);
    // The devices, drawn for one frame of the page and kept: a pan inside
    // the page's box only moves the window's outline over them.
    const layer = document.createElement('canvas');
    layer.width = el.width;
    layer.height = el.height;
    const pen = layer.getContext('2d');
    let layerFor: { frame: Frame; of: typeof now.current } | null = null;
    let frame = 0;
    let shown: Frame = { x: 0, y: 0, scale: 1 };

    const devices = (pen: CanvasRenderingContext2D, f: Frame) => {
      const { nodes, health, ground, moved } = now.current;
      const palette = canvasPalette(ground);
      const colours = statusColors(ground);
      const st = useStore.getState();
      pen.setTransform(ratio, 0, 0, ratio, 0, 0);
      // One fill per colour.
      const groups = new Map<string, TopoNode[]>();
      const alarms: { n: TopoNode; status: HealthStatus }[] = [];
      // Sections and boundaries: outlines, under the devices they hold.
      const areas: TopoNode[] = [];
      for (const n of nodes) {
        const status = health && n.type !== 'note' ? st.nodeStatus(n.id) : 'unknown';
        const alarm = status === 'down' || status === 'warning';
        if (alarm) alarms.push({ n, status });
        if (isContainer(n)) {
          if (!alarm) areas.push(n);
          continue;
        }
        const colour = overviewColour(n, status, ground);
        let g = groups.get(colour);
        if (!g) {
          g = [];
          groups.set(colour, g);
        }
        g.push(n);
      }
      const box = (n: TopoNode, least: number) => {
        const p = moved?.get(n.id)?.position ?? n.position;
        const w = Math.max(least, (n.width ?? n.measured?.width ?? 76) / f.scale);
        const h = Math.max(least, (n.height ?? n.measured?.height ?? 76) / f.scale);
        return { x: (p.x - f.x) / f.scale, y: (p.y - f.y) / f.scale, w, h };
      };
      pen.lineWidth = 1;
      pen.strokeStyle = palette.minimapNode;
      for (const n of areas) {
        const b = box(n, 3);
        pen.strokeRect(b.x, b.y, b.w, b.h);
      }
      for (const [colour, members] of groups) {
        pen.fillStyle = colour;
        pen.beginPath();
        for (const n of members) {
          const b = box(n, 1);
          pen.rect(b.x, b.y, b.w, b.h);
        }
        pen.fill();
      }
      // Health by shape as well as colour: a device that is down is
      // outlined dashed, one warning outlined solid, and neither is drawn
      // too small to find.
      for (const { n, status } of alarms) {
        const b = box(n, 3);
        if (!isContainer(n)) {
          pen.fillStyle = colours[status];
          pen.fillRect(b.x, b.y, b.w, b.h);
        }
        pen.strokeStyle = colours[status];
        pen.setLineDash(status === 'down' ? [2, 1] : []);
        pen.strokeRect(b.x - 1.5, b.y - 1.5, b.w + 3, b.h + 3);
      }
      pen.setLineDash([]);
    };

    const draw = () => {
      frame = 0;
      const s = flow.getState();
      const [tx, ty, zoom] = s.transform;
      const view = { x: -tx / zoom, y: -ty / zoom, width: s.width / zoom, height: s.height / zoom };
      const f = overviewFrame(now.current.bounds, view, width, height);
      shown = f;
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.clearRect(0, 0, el.width, el.height);
      if (now.current.moved || !pen) {
        // A drag changes the picture on every frame: drawn straight onto
        // the overview, with nothing kept that the next frame would only
        // throw away.
        devices(ctx, f);
        layerFor = null;
      } else {
        if (!layerFor || layerFor.of !== now.current || layerFor.frame.x !== f.x || layerFor.frame.y !== f.y || layerFor.frame.scale !== f.scale) {
          pen.setTransform(1, 0, 0, 1, 0, 0);
          pen.clearRect(0, 0, layer.width, layer.height);
          devices(pen, f);
          layerFor = { frame: f, of: now.current };
        }
        ctx.setTransform(1, 0, 0, 1, 0, 0);
        ctx.drawImage(layer, 0, 0);
      }
      // Everything but the window, under a wash.
      ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
      ctx.fillStyle = canvasPalette(now.current.ground).minimapMask;
      ctx.beginPath();
      ctx.rect(0, 0, width, height);
      ctx.rect((view.x - f.x) / f.scale, (view.y - f.y) / f.scale, view.width / f.scale, view.height / f.scale);
      ctx.fill('evenodd');
    };
    wake.current = () => {
      if (!frame) frame = requestAnimationFrame(draw);
    };
    const unsubscribe = flow.subscribe((s, prev) => {
      if (s.transform !== prev.transform || s.width !== prev.width || s.height !== prev.height) wake.current();
    });
    wake.current();

    // A drag on the overview moves the view with it; a click centres the
    // view where it fell; the wheel zooms.
    let from: { x: number; y: number; view: { x: number; y: number; zoom: number }; scale: number; far: boolean } | null = null;
    const down = (e: PointerEvent) => {
      if (e.button !== 0) return;
      e.preventDefault();
      el.setPointerCapture(e.pointerId);
      from = { x: e.clientX, y: e.clientY, view: rf.getViewport(), scale: shown.scale * (width / el.getBoundingClientRect().width), far: false };
    };
    const move = (e: PointerEvent) => {
      if (!from) return;
      if (Math.hypot(e.clientX - from.x, e.clientY - from.y) > 3) from.far = true;
      if (!from.far) return;
      const { view, scale } = from;
      void rf.setViewport({ x: view.x - (e.clientX - from.x) * scale * view.zoom, y: view.y - (e.clientY - from.y) * scale * view.zoom, zoom: view.zoom });
    };
    const up = (e: PointerEvent) => {
      const press = from;
      from = null;
      if (!press || press.far || e.type !== 'pointerup') return;
      const box = el.getBoundingClientRect();
      const k = width / box.width;
      const x = shown.x + (e.clientX - box.left) * k * shown.scale;
      const y = shown.y + (e.clientY - box.top) * k * shown.scale;
      void rf.setCenter(x, y, { zoom: rf.getZoom() });
    };
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      const by = -e.deltaY * (e.deltaMode === 1 ? 0.05 : e.deltaMode ? 1 : 0.002);
      void rf.zoomTo(rf.getZoom() * 2 ** by);
    };
    el.addEventListener('pointerdown', down);
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', up);
    el.addEventListener('pointercancel', up);
    el.addEventListener('wheel', wheel, { passive: false });
    return () => {
      if (frame) cancelAnimationFrame(frame);
      unsubscribe();
      wake.current = () => {};
      el.removeEventListener('pointerdown', down);
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up);
      el.removeEventListener('pointercancel', up);
      el.removeEventListener('wheel', wheel);
    };
  }, [flow, rf, width, height]);

  return (
    <Panel position="bottom-right" className={`react-flow__minimap cv-minimap is-canvas${health ? ' is-health' : ''}${quiet ? ' is-quiet' : ''}`} style={{ width, height }}>
      <canvas ref={canvas} className="cv-minimap-canvas nodrag nopan nowheel" data-region="minimap-canvas" role="img"
        aria-label={t('canvas.overview.label')} title={t('canvas.overview.label')} />
    </Panel>
  );
});

/** Whether the whole page is in the window: the overview then says nothing
 *  the page does not, and fades back. */
export function useWholePageInView(): boolean {
  const bounds = useStore(pageBounds);
  return useFlowStore((s) => {
    if (!bounds) return true;
    if (!s.width || !s.height) return false;
    const [x, y, zoom] = s.transform;
    return (
      bounds.x * zoom + x >= -8 &&
      bounds.y * zoom + y >= -8 &&
      (bounds.x + bounds.width) * zoom + x <= s.width + 8 &&
      (bounds.y + bounds.height) * zoom + y <= s.height + 8
    );
  });
}
