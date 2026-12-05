import { memo, useEffect, useRef } from 'react';
import { useStoreApi } from '@xyflow/react';

import { dotStreams, mutedDots, pointAlong, subscribeDots } from './dotStreams';

/** Three dots a link, evenly spaced, each with one trailing companion:
 *  smaller, dimmer and slightly behind. Reads as a comet without the cost of
 *  a particle system. The reverse stream of a two-way link is thinner and
 *  dimmer, so it reads as two streams rather than one crowded one. */
const DOTS = 3;
const TRAIL = [
  { r: 3.2, opacity: 0.95, lag: 0 },
  { r: 2.0, opacity: 0.4, lag: 0.1 },
] as const;
/** Past this many links in view, each carries one dot instead of three: the
 *  picture is a field of dots either way, and a third of the drawing. */
const MANY_LINKS = 1500;

/**
 * Every travelling dot on the canvas, drawn in one pass per frame.
 *
 * A child of the React Flow pane, the size of it, in screen pixels: each
 * frame reads the viewport's pan and zoom and places the dots itself, so
 * nothing in React re-renders while they move. It draws only the links in
 * view, runs only while there is a stream to draw, and stops while the window
 * is hidden.
 */
export const LinkDots = memo(function LinkDots() {
  const canvas = useRef<HTMLCanvasElement>(null);
  const flow = useStoreApi();

  useEffect(() => {
    const el = canvas.current;
    const ctx = el?.getContext('2d');
    if (!el || !ctx) return;
    let frame = 0;
    let width = 0;
    let height = 0;
    let ratio = 1;
    let drawn = false;
    const at = { x: 0, y: 0 };
    // The view the dots on the canvas were drawn for, and whether they are
    // carried by a transform while the view is moved by hand.
    const drawnFor = { tx: 0, ty: 0, zoom: 1 };
    let carried = false;
    // A stream added, changed or taken away, or the muted links changed,
    // since the dots were last drawn: what is carried is out of date.
    let changed = false;
    // Whether the canvas is kept as a layer of its own (`is-live`): only
    // while there are dots to draw.
    let live = false;
    const domNode = () => flow.getState().domNode;

    const fit = () => {
      const box = el.getBoundingClientRect();
      ratio = window.devicePixelRatio || 1;
      width = box.width;
      height = box.height;
      el.width = Math.max(1, Math.round(width * ratio));
      el.height = Math.max(1, Math.round(height * ratio));
    };

    const draw = (now: number) => {
      frame = 0;
      const streams = dotStreams();
      if (live !== streams.size > 0) {
        live = streams.size > 0;
        el.classList.toggle('is-live', live);
      }
      // While the view is panned or zoomed by hand (`data-moving`, set by the
      // canvas) the dots stand still where they were and are carried with
      // the drawing by a transform, which the compositor applies: redrawn
      // on every frame of a gesture, they had the browser paint and layer
      // the drawing again for each. They move on once it ends. A change to
      // what is drawn is drawn at once, and carried from there.
      if (drawn && !changed && !document.hidden && streams.size > 0 && domNode()?.hasAttribute('data-moving')) {
        const [tx, ty, zoom] = flow.getState().transform;
        const k = zoom / drawnFor.zoom;
        el.style.transform = `translate(${tx - k * drawnFor.tx}px, ${ty - k * drawnFor.ty}px) scale(${k})`;
        carried = true;
        frame = requestAnimationFrame(draw);
        return;
      }
      if (carried) {
        el.style.transform = '';
        carried = false;
      }
      ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
      if (drawn) ctx.clearRect(0, 0, width, height);
      drawn = false;
      changed = false;
      if (streams.size === 0 || document.hidden) return; // and no next frame
      const [tx, ty, zoom] = flow.getState().transform;
      drawnFor.tx = tx;
      drawnFor.ty = ty;
      drawnFor.zoom = zoom;
      // Too small to see: a dot under half a pixel across is nothing but work.
      if (zoom * TRAIL[0].r >= 0.5) {
        // The part of the diagram on screen, with room for a dot's radius.
        const x1 = -tx / zoom - 8;
        const y1 = -ty / zoom - 8;
        const x2 = (width - tx) / zoom + 8;
        const y2 = (height - ty) / zoom + 8;
        const seconds = now / 1000;
        const dots = streams.size > MANY_LINKS ? 1 : DOTS;
        const muted = mutedDots();
        for (const [id, s] of streams) {
          if (muted.size > 0 && muted.has(id)) continue;
          if (s.maxX < x1 || s.minX > x2 || s.maxY < y1 || s.minY > y2) continue;
          ctx.fillStyle = s.color;
          const phase = seconds / s.duration;
          for (let i = 0; i < dots; i++) {
            for (const t of TRAIL) {
              const f = phase + i / dots - t.lag;
              const along = f - Math.floor(f);
              if (s.forward && pointAlong(s, along, at)) {
                ctx.globalAlpha = t.opacity;
                ctx.beginPath();
                ctx.arc(at.x * zoom + tx, at.y * zoom + ty, t.r * zoom, 0, Math.PI * 2);
                ctx.fill();
                drawn = true;
              }
              if (s.reverse && pointAlong(s, 1 - along, at)) {
                ctx.globalAlpha = t.opacity * 0.75;
                ctx.beginPath();
                ctx.arc(at.x * zoom + tx, at.y * zoom + ty, t.r * 0.72 * zoom, 0, Math.PI * 2);
                ctx.fill();
                drawn = true;
              }
            }
          }
        }
        ctx.globalAlpha = 1;
      }
      frame = requestAnimationFrame(draw);
    };
    const wake = () => {
      if (!frame) frame = requestAnimationFrame(draw);
    };

    fit();
    const resized = new ResizeObserver(() => {
      fit();
      wake();
    });
    resized.observe(el);
    const unsubscribe = subscribeDots(() => {
      changed = true;
      wake();
    });
    document.addEventListener('visibilitychange', wake);
    wake();
    return () => {
      if (frame) cancelAnimationFrame(frame);
      resized.disconnect();
      unsubscribe();
      document.removeEventListener('visibilitychange', wake);
    };
  }, [flow]);

  return <canvas ref={canvas} className="cv-link-dots" data-region="link-dots" aria-hidden />;
});
