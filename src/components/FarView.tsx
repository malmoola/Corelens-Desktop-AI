/**
 * The far view's canvas, and the pointer on it.
 *
 * One canvas over the pane, the size of it, in screen pixels: each frame
 * that the view or the page changed reads React Flow's pan and zoom and
 * draws the page as lib/farView.ts lays it out. It takes no pointer events
 * itself: the pane under it still pans, zooms and draws the selection box
 * as it always did. What is new is a press on a device, which the canvas's
 * own wrapper hands here before the pane sees it (`farHand`): a click
 * selects it, a drag moves it and what is selected with it, through the
 * same changes a dragged element sends.
 */
import { memo, useEffect, useLayoutEffect, useMemo, useRef } from 'react';
import { useStoreApi, type NodeChange } from '@xyflow/react';

import { t } from '../i18n';
import { isCollapsed } from '../lib/collapse';
import { deviceAt, farScene, paintFar, type FarDevice, type FarScene } from '../lib/farView';
import { stepAlong } from '../lib/linkStyle';
import { isEditable, layersOf } from '../lib/layers';
import { activePage } from '../lib/pages';
import { useFarView } from '../state/farView';
import { foldsNow, useRuntimeSlowly, useStore, type TopoEdge, type TopoNode } from '../state/store';
import { canvasPalette } from '../theme';
import { colouringFor, groundFor } from '../themes/blueprint-classic';

/** A press on the far view, offered by the canvas's wrapper before the pane
 *  hears of it. Answers whether it took the press: one on a device is
 *  taken, one on empty canvas is the pane's. */
export const farHand: { press: ((e: React.PointerEvent) => boolean) | null; swallowClick: boolean } = { press: null, swallowClick: false };

/** How far the pointer travels, in screen pixels, before a press on a
 *  device is a drag of it and not a click. */
const DRAG_START_PX = 3;

export interface FarViewProps {
  /** The objects drawn, where a drag has them, in stacking order. */
  nodes: readonly TopoNode[];
  /** The page's links as looked at. */
  edges: readonly TopoEdge[];
  /** What a filter or focus leaves lit; null when nothing is faded. */
  lit: ReadonlySet<string> | null;
  /** What can be selected: of a folded site, what no filter hides. */
  reach: ReadonlySet<string>;
  /** The page is drawn far and worked from here. False while the elements
   *  are taking it back: the canvas still draws what they have not. */
  live: boolean;
  /** The devices drawn as elements so far, while they take the page back. */
  elements: ReadonlySet<string> | null;
  /** Nothing is drawn yet: the view a page opens at has not been set. */
  blank: boolean;
  onNodesChange: (changes: NodeChange<TopoNode>[]) => void;
  onDragStart: () => void;
  onDragStop: () => void;
}

export const FarView = memo(function FarView({ nodes, edges, lit, reach, live, elements, blank, onNodesChange, onDragStart, onDragStop }: FarViewProps) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const flow = useStoreApi();
  const ground = useStore((s) => groundFor(s.settings.canvasTheme, s.settings.ground));
  const colourBy = useStore((s) => colouringFor(s.settings.canvasTheme, activePage(s.doc).canvas.colourBy));
  const highlight = useStore((s) => s.canvasHighlight);
  const path = useStore((s) => s.canvasPath);
  const pathLit = useStore((s) => s.highlightOwner === 'path');
  const picked = useStore((s) => s.selectedNodeId);
  // A device's health is read from the probes, their results and whether a
  // session runs; the results are listened to slowly, as a panel does: far
  // out nobody reads a colour changing faster.
  const runtime = useRuntimeSlowly();
  const session = useStore((s) => s.session.state);
  const probes = useStore((s) => s.doc.probes);
  const caught = useFarView((s) => s.caught);

  const scene = useMemo<FarScene>(() => {
    void runtime;
    void session;
    void probes;
    const st = useStore.getState();
    return farScene({
      nodes,
      edges,
      ground,
      colourBy,
      statusOf: st.nodeStatus,
      linkStatusOf: st.linkStatus,
      lit,
      highlight,
      picked,
      traced: path ? (id) => stepAlong(path, id) !== 0 : undefined,
      onlyTraced: pathLit,
    });
  }, [nodes, edges, ground, colourBy, lit, highlight, picked, path, pathLit, runtime, session, probes]);

  // What the pointer and the keys work from, for as long as this is what
  // the page is worked through.
  useLayoutEffect(() => {
    useFarView.getState().setScene(live ? scene : null);
  }, [scene, live]);
  useEffect(() => () => useFarView.getState().setScene(null), []);

  // What a frame draws from, read as the frame arrives.
  const now = useRef({ scene, caught, elements, blank, ground, reach });
  const wake = useRef<() => void>(() => {});
  useLayoutEffect(() => {
    now.current = { scene, caught, elements, blank, ground, reach };
    wake.current();
  }, [scene, caught, elements, blank, ground, reach]);

  useEffect(() => {
    const el = canvas.current;
    const ctx = el?.getContext('2d');
    if (!el || !ctx) return;
    let frame = 0;
    let width = 0;
    let height = 0;
    let ratio = 1;
    let painted = { devices: -1, links: -1 };
    const fit = () => {
      const box = el.getBoundingClientRect();
      ratio = window.devicePixelRatio || 1;
      width = box.width;
      height = box.height;
      el.width = Math.max(1, Math.round(width * ratio));
      el.height = Math.max(1, Math.round(height * ratio));
    };
    const draw = () => {
      frame = 0;
      const { scene, caught, elements, blank, ground } = now.current;
      ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
      ctx.clearRect(0, 0, width, height);
      const [x, y, zoom] = flow.getState().transform;
      const palette = canvasPalette(ground);
      const did = blank
        ? { devices: 0, links: 0, names: 0 }
        : paintFar(ctx, scene, { x, y, zoom }, width, height, { ink: palette.neutralNode, selection: palette.selection, caught, elements });
      // How much the picture holds, where a test or a bench can read it;
      // written only when it changes, so a pan writes nothing.
      if (did.devices !== painted.devices || did.links !== painted.links) {
        painted = did;
        el.dataset.devices = String(did.devices);
        el.dataset.links = String(did.links);
      }
      (el as HTMLCanvasElement & { paints?: number }).paints = ((el as HTMLCanvasElement & { paints?: number }).paints ?? 0) + 1;
    };
    wake.current = () => {
      if (!frame) frame = requestAnimationFrame(draw);
    };
    fit();
    const resized = new ResizeObserver(() => {
      fit();
      wake.current();
    });
    resized.observe(el);
    // The view moved: the picture is drawn again in the frame the drawing
    // under it moves in.
    const unsubscribe = flow.subscribe((s, prev) => {
      if (s.transform !== prev.transform) wake.current();
    });
    wake.current();
    return () => {
      if (frame) cancelAnimationFrame(frame);
      resized.disconnect();
      unsubscribe();
      wake.current = () => {};
    };
  }, [flow]);

  // The pointer. A press on a device is taken here; everything else is
  // left to the pane.
  const handlers = useRef({ onNodesChange, onDragStart, onDragStop });
  useLayoutEffect(() => {
    handlers.current = { onNodesChange, onDragStart, onDragStop };
  });
  useEffect(() => {
    if (!live) return;
    const root = flow.getState().domNode;
    const pane = root?.querySelector<HTMLElement>('.react-flow__pane') ?? null;
    /** The device under a point of the window. */
    const under = (clientX: number, clientY: number): FarDevice | null => {
      const s = flow.getState();
      const box = s.domNode?.getBoundingClientRect();
      if (!box) return null;
      const [tx, ty, zoom] = s.transform;
      return deviceAt(now.current.scene, (clientX - box.left - tx) / zoom, (clientY - box.top - ty) / zoom, zoom);
    };

    farHand.press = (e) => {
      if (e.button !== 0 || e.altKey || !e.isPrimary) return false;
      if (!(e.target as HTMLElement).classList?.contains('react-flow__pane')) return false;
      const hit = under(e.clientX, e.clientY);
      if (!hit) return false;
      const st = useStore.getState();
      const page = activePage(st.doc);
      // A folded site's box is what it holds: pressed, selected and carried
      // as those are.
      const inBox = isCollapsed(hit.id) ? new Set(foldsNow(st).behind.get(hit.id) ?? []) : null;
      const node = page.nodes.find((n) => (inBox ? inBox.has(n.id) : n.id === hit.id));
      if (!node) return false;
      // Less, of a box, what a filter hides of it.
      const picks = inBox ? [...inBox].filter((id) => now.current.reach.has(id)) : [node.id];
      const isMarked = () => {
        const on = activePage(useStore.getState().doc).nodes;
        return inBox ? on.some((n) => n.selected && inBox.has(n.id)) : Boolean(on.find((n) => n.id === node.id)?.selected);
      };
      const alone = () => {
        const st = useStore.getState();
        st.selectOnly(inBox ? null : node.id, null);
        if (inBox) st.selectAll(new Set(picks));
      };
      const zoom = flow.getState().transform[2];
      const adding = e.ctrlKey || e.metaKey || e.shiftKey;
      const layers = layersOf(page.canvas.layers);
      const fixed = (n: TopoNode) => Boolean((n.data as { locked?: boolean }).locked) || !isEditable((n.data as { layers?: string[] }).layers, layers);
      const from = { x: e.clientX, y: e.clientY };
      // What a drag carries, and where each stood: decided as it starts.
      let carried: { id: string; x: number; y: number }[] | null = null;
      let last: { dx: number; dy: number } | null = null;
      const changesAt = (dragging: boolean): NodeChange<TopoNode>[] =>
        (carried ?? []).map((c) => ({ type: 'position' as const, id: c.id, position: { x: c.x + (last?.dx ?? 0), y: c.y + (last?.dy ?? 0) }, dragging }));
      const move = (ev: PointerEvent) => {
        const dx = ev.clientX - from.x;
        const dy = ev.clientY - from.y;
        if (!carried) {
          if (Math.hypot(dx, dy) < DRAG_START_PX || st.viewOnly || (!inBox && fixed(node))) return;
          // A device dragged while it is not selected is selected alone,
          // as one dragged by its element is.
          if (!isMarked()) alone();
          const going = activePage(useStore.getState().doc).nodes.filter((n) => !fixed(n) && (inBox?.has(n.id) || (n.selected && now.current.scene.at.has(n.id))));
          carried = going.map((n) => ({ id: n.id, x: n.position.x, y: n.position.y }));
          handlers.current.onDragStart();
        }
        last = { dx: dx / zoom, dy: dy / zoom };
        handlers.current.onNodesChange(changesAt(true));
      };
      const end = () => {
        window.removeEventListener('pointermove', move);
        window.removeEventListener('pointerup', end);
        window.removeEventListener('pointercancel', end);
        // The click that follows the release is this press's, not one on
        // empty canvas: the pane must not take it for one and let go of
        // the selection.
        farHand.swallowClick = true;
        window.setTimeout(() => {
          farHand.swallowClick = false;
        }, 0);
        if (carried) {
          handlers.current.onNodesChange(changesAt(false));
          handlers.current.onDragStop();
          return;
        }
        const s = useStore.getState();
        const marked = isMarked();
        if (adding) {
          // Ctrl, Command or Shift adds it to what is selected, or takes it out.
          if (inBox && marked) s.unselectFolded(hit.id);
          else s.onNodesChange(picks.map((id) => ({ type: 'select' as const, id, selected: !marked })));
          if (!marked && !inBox) s.select(node.id, null);
        } else alone();
      };
      window.addEventListener('pointermove', move);
      window.addEventListener('pointerup', end);
      window.addEventListener('pointercancel', end);
      return true;
    };

    // For the harnesses and the bench, which have no element to ask what a
    // point of the far view lands on. Both conditions are replaced at build
    // time: an ordinary build carries none of this.
    if (import.meta.env.DEV || import.meta.env.VITE_BENCH === '1') {
      (window as unknown as { __cvFar?: { at: (x: number, y: number) => string | null } }).__cvFar = { at: (x, y) => under(x, y)?.id ?? null };
    }

    // Over a device the pointer says it can be taken, and its name is the
    // pane's tooltip: the only place far out where a name can be read.
    let hoverFrame = 0;
    let at: { x: number; y: number } | null = null;
    let named: string | null = null;
    const hover = () => {
      hoverFrame = 0;
      if (!pane || !at) return;
      const hit = under(at.x, at.y);
      const name = hit ? hit.label || ' ' : null;
      if (name === named) return;
      named = name;
      pane.style.cursor = hit ? 'pointer' : '';
      if (name && name.trim()) pane.title = name;
      else pane.removeAttribute('title');
    };
    const onMove = (e: PointerEvent) => {
      if (e.buttons !== 0 || e.target !== pane) {
        at = null;
        return;
      }
      at = { x: e.clientX, y: e.clientY };
      if (!hoverFrame) hoverFrame = requestAnimationFrame(hover);
    };
    root?.addEventListener('pointermove', onMove, { passive: true });
    return () => {
      delete (window as unknown as { __cvFar?: unknown }).__cvFar;
      farHand.press = null;
      root?.removeEventListener('pointermove', onMove);
      if (hoverFrame) cancelAnimationFrame(hoverFrame);
      if (pane) {
        pane.style.cursor = '';
        pane.removeAttribute('title');
      }
    };
  }, [flow, live]);

  return (
    <canvas
      ref={canvas}
      className="cv-far-view"
      data-region="far-view"
      data-live={live ? 'true' : undefined}
      role="img"
      aria-label={t('farView.label', { devices: t('plural.device', { count: scene.count }), links: t('plural.link', { count: scene.links.length }) })}
    />
  );
});
