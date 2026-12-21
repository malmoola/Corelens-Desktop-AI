/**
 * The sheet the diagram is drawn on.
 *
 * A white viewport is a flat field with objects floating in it and no edge
 * anywhere; Visio and Lucidchart paint a neutral desk and float a real page on
 * it, and that contrast is what makes the white look white.
 *
 * Drawn in flow coordinates through React Flow's viewport portal rather than
 * as a node in the document. A node would have to be kept out of the
 * monitored-objects table, out of exports, out of the save payload, out of
 * select-all, out of the crawl merge and out of every count — six places to
 * remember and one to forget. Nothing here is in `doc.nodes`, so there is
 * nothing to filter.
 *
 * The grid follows the zoom — the gap doubles or halves so the
 * lines on screen stay between 8 and 16 px, a major every fifth — and is
 * drawn as lines, dots or not at all. The sheet grows under content unless
 * the page says it should not.
 */
import { memo, useEffect, useMemo } from 'react';
import { useStore as useFlowStore } from '@xyflow/react';

import { ViewportPortal } from './flowLayers';

import { useStore } from '../state/store';
import { gridSpacing, gridZoom } from '../lib/gridScale';
import { isVisible, layersOf } from '../lib/layers';
import { DEFAULT_PAGE, effectivePage, sameRect } from '../lib/pageRect';
import { marginRect } from '../lib/pageSize';
import { activePage } from '../lib/pages';

export const Page = memo(function Page() {
  const canvas = useStore((s) => activePage(s.doc).canvas);
  // Defaulted on: a document saved before the sheet existed has no value here,
  // and reading that as "off" leaves a blank sheet with no grid on it.
  const gridEnabled = canvas.gridEnabled ?? true;
  const gridStyle = gridEnabled ? (canvas.gridStyle ?? 'lines') : 'none';
  const pageEnabled = canvas.sheet ?? true;
  const growPage = canvas.growPage ?? true;
  const showMargins = canvas.showMargins ?? false;
  const nodes = useStore((s) => activePage(s.doc).nodes);
  const canvasLayers = canvas.layers;
  const stored = canvas.sheetRect;
  const setCanvas = useStore((s) => s.setCanvas);
  const viewOnly = useStore((s) => s.viewOnly);
  // Only the zoom, so a pan does not redraw the grid, and only in steps:
  // the pattern is drawn again when its gap changes or a line or dot would
  // look a different size, not on every tick of a zoom.
  const zoom = useFlowStore((s) => gridZoom(s.transform[2]));
  const spacing = useMemo(() => gridSpacing(zoom), [zoom]);

  // The sheet as it should be drawn right now: grown live while a node is
  // dragged past the edge. Only the nodes of the current view hold it open —
  // a device on a hidden view should not.
  const rect = useMemo(() => {
    if (!growPage) return stored ?? DEFAULT_PAGE;
    const layers = layersOf(canvasLayers);
    const shown = layers.some((l) => !l.visible)
      ? nodes.filter((n) => isVisible((n.data as { layers?: string[] }).layers, layers))
      : nodes;
    return effectivePage(stored, shown);
  }, [nodes, canvasLayers, stored, growPage]);

  // Growth is remembered a moment after it happens, not on every frame of the
  // drag — and never written when nothing grew, so dragging inside the sheet
  // does not dirty the document.
  useEffect(() => {
    if (!growPage || viewOnly) return;
    if (stored && sameRect(stored, rect)) return;
    const t = setTimeout(() => setCanvas({ sheetRect: rect }), 400);
    return () => clearTimeout(t);
  }, [rect, stored, setCanvas, growPage, viewOnly]);

  if (!pageEnabled) return null;

  const { minor, major } = spacing;
  // A dot's radius in flow units, so it keeps its size on screen.
  const dot = Math.max(0.5, 1.1 / zoom);

  return (
    <ViewportPortal>
      <div
        className="cv-page"
        data-grid={gridStyle}
        data-grid-minor={minor}
        style={{
          position: 'absolute',
          left: rect.x,
          top: rect.y,
          width: rect.w,
          height: rect.h,
        }}
      >
        {/* The grid lives inside the page, so it stops at the paper's edge
            instead of tiling the whole desk. A grid that runs off into the
            distance is the thing that makes a viewport look infinite and a
            page look like nothing in particular. */}
        {/* The print margin, 10 mm in from the edge. */}
        {showMargins && (() => {
          const m = marginRect({ x: 0, y: 0, w: rect.w, h: rect.h });
          return <div className="cv-page-margins" data-region="page-margins" style={{ left: m.x, top: m.y, width: m.w, height: m.h }} />;
        })()}
        {gridStyle !== 'none' && (
          <svg className="cv-page-grid" width="100%" height="100%" aria-hidden>
            <defs>
              {gridStyle === 'lines' ? (
                <>
                  <pattern id="cv-grid-minor" width={minor} height={minor} patternUnits="userSpaceOnUse">
                    <path d={`M ${minor} 0 L 0 0 0 ${minor}`} fill="none" stroke="var(--grid-minor)" strokeWidth={Math.min(1, 1 / zoom)} />
                  </pattern>
                  <pattern id="cv-grid-major" width={major} height={major} patternUnits="userSpaceOnUse">
                    <rect width={major} height={major} fill="url(#cv-grid-minor)" />
                    <path d={`M ${major} 0 L 0 0 0 ${major}`} fill="none" stroke="var(--grid-major)" strokeWidth={Math.min(1, 1 / zoom)} />
                  </pattern>
                </>
              ) : (
                <>
                  <pattern id="cv-grid-minor" width={minor} height={minor} patternUnits="userSpaceOnUse">
                    <circle cx={0} cy={0} r={dot} fill="var(--grid-major)" />
                  </pattern>
                  <pattern id="cv-grid-major" width={major} height={major} patternUnits="userSpaceOnUse">
                    <rect width={major} height={major} fill="url(#cv-grid-minor)" />
                    <circle cx={0} cy={0} r={dot * 1.8} fill="var(--grid-major)" />
                  </pattern>
                </>
              )}
            </defs>
            <rect width="100%" height="100%" fill="url(#cv-grid-major)" />
          </svg>
        )}
      </div>
    </ViewportPortal>
  );
});
