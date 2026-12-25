/**
 * Freehand ink on the canvas: the strokes, drawn in diagram
 * coordinates so they move with the view; the pen and eraser; and the
 * show/hide toggle.
 *
 * With a tool in hand a transparent sheet lies over the canvas and takes the
 * pointer, so a stroke never drags a device by accident. Escape puts the tool
 * down.
 */
import { memo, useEffect, useRef } from 'react';
import { useReactFlow } from '@xyflow/react';

import { ViewportPortal } from './flowLayers';
import { uid } from '../lib/id';
import { hitsStroke, safeStroke, simplifyStroke, strokePath, type InkStroke } from '../lib/ink';
import { activePage } from '../lib/pages';
import { useStore } from '../state/store';

export const InkStrokes = memo(function InkStrokes() {
  const canvas = useStore((s) => activePage(s.doc).canvas);
  const drawing = useStore((s) => s.inkDraft);
  if (canvas.inkHidden) return null;
  const strokes = (canvas.ink ?? []).map(safeStroke).filter((s): s is InkStroke => s !== null);
  if (strokes.length === 0 && !drawing) return null;
  return (
    <ViewportPortal>
      <svg className="cv-ink" style={{ position: 'absolute', left: 0, top: 0, overflow: 'visible', pointerEvents: 'none' }} width={1} height={1} aria-hidden="true">
        {strokes.map((s) => (
          <path key={s.id} data-stroke={s.id} d={strokePath(s.points)} fill="none" stroke={s.color} strokeWidth={s.width} strokeLinecap="round" strokeLinejoin="round" />
        ))}
        {drawing && (
          <path d={strokePath(drawing.points)} fill="none" stroke={drawing.color} strokeWidth={drawing.width} strokeLinecap="round" strokeLinejoin="round" />
        )}
      </svg>
    </ViewportPortal>
  );
});

export const InkTools = memo(function InkTools() {
  const rf = useReactFlow();
  const tool = useStore((s) => s.inkTool);
  const setTool = useStore((s) => s.setInkTool);
  const hidden = useStore((s) => activePage(s.doc).canvas.inkHidden ?? false);
  const draft = useRef<InkStroke | null>(null);
  /** Whether the eraser has rubbed out a stroke since it was pressed: what
   *  one drag of it takes away comes back with one Undo. */
  const erased = useRef(false);

  useEffect(() => {
    if (!tool) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setTool(null);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [tool, setTool]);

  const at = (e: React.PointerEvent) => rf.screenToFlowPosition({ x: e.clientX, y: e.clientY });
  const eraseAt = (e: React.PointerEvent) => {
    const p = at(e);
    const zoom = rf.getZoom();
    const hit = [...(activePage(useStore.getState().doc).canvas.ink ?? [])].reverse().find((s) => hitsStroke(s, p.x, p.y, 6 / zoom));
    if (!hit) return;
    useStore.getState().removeInkStroke(hit.id, erased.current);
    erased.current = true;
  };

  // The pen, the eraser, the inks and the width are chosen on the canvas
  // strip (CanvasToolbar); this is only the sheet that takes the strokes.
  return (
    <>
      {tool && (
        <div
          className={`cv-ink-sheet is-${tool.mode}`}
          onPointerDown={(e) => {
            if (e.button !== 0) return;
            (e.target as HTMLElement).setPointerCapture(e.pointerId);
            if (tool.mode === 'eraser') {
              erased.current = false;
              eraseAt(e);
              return;
            }
            if (hidden) useStore.getState().setCanvas({ inkHidden: false });
            const p = at(e);
            draft.current = { id: uid(), points: [p.x, p.y], color: tool.color, width: tool.width };
            useStore.setState({ inkDraft: draft.current });
          }}
          onPointerMove={(e) => {
            if (e.buttons !== 1) return;
            if (tool.mode === 'eraser') {
              eraseAt(e);
              return;
            }
            const d = draft.current;
            if (!d) return;
            const p = at(e);
            const [lx, ly] = [d.points[d.points.length - 2]!, d.points[d.points.length - 1]!];
            if (Math.hypot(p.x - lx, p.y - ly) * rf.getZoom() < 2) return;
            d.points = [...d.points, p.x, p.y];
            useStore.setState({ inkDraft: { ...d } });
          }}
          onPointerUp={() => {
            const d = draft.current;
            draft.current = null;
            useStore.setState({ inkDraft: null });
            if (!d) return;
            useStore.getState().addInkStroke({ ...d, points: simplifyStroke(d.points, 1 / rf.getZoom()) });
          }}
        />
      )}
    </>
  );
});
