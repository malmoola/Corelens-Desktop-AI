/**
 * A diagnosis drawn on the map.
 *
 * A path report draws each leg over the links it takes, in the path colour
 * with an arrow the way the packet travels and dots moving along it as far
 * as the break; the links past the break in a pattern no link kind uses;
 * the break's device ringed and badged; a hop that passes traffic but not
 * cleanly marked by a shape of its own; and a step the drawing has no link
 * for as a dashed ghost labelled as not on the diagram. Any other report
 * rings each device by its worst finding, marks the link a finding about a
 * port is on, marks what was not checked, and badges the top cause.
 *
 * One SVG and one layer of buttons in React Flow's viewport, reading the
 * links' geometry from the page's link layout and the devices' boxes from
 * React Flow, so nothing on a link or a device re-renders for it. Its
 * badges are buttons a keyboard reaches, and none of its classes is one the
 * far zoom hides, so they stay at every zoom. Everything it writes that came
 * from a device is React text, never markup.
 */
import { memo, useCallback, useEffect, useMemo } from 'react';
import { useStore as useFlowStore, type ReactFlowState } from '@xyflow/react';

import { t } from '../../i18n';
import { canvasPalette, statusColors } from '../../theme';
import { activePage } from '../../lib/pages';
import { badgeHops, findingMarks, legsOf, pathOverlay, type FindingMarks, type PathOverlay } from '../../lib/diagnosisOverlay';
import { linkPath } from '../../lib/linkPath';
import { measurePath } from '../../lib/pathMeasure';
import type { DiagnoseReport } from '../../lib/ipc';
import { linkLayoutOf, useLinkLayoutVersion } from '../../state/linkLayoutStore';
import { useStore, type TopoEdge } from '../../state/store';
import type { LinkData } from '../../types/domain';
import { ViewportPortal } from '../flowLayers';
import { pointAlong, setDots, setMutedDots, type MeasuredStream } from './dotStreams';
import { groundFor } from '../../themes/blueprint-classic';

/** Seconds a dot takes along one link of the path. */
const DOT_SECONDS = 1.8;
/** The two patterns only this overlay draws: a link past the break, and a
 *  step the drawing has no link for. No link kind or health uses either. */
export const UNREACHED_DASH = '3 3 3 9';
export const GAP_DASH = '14 4 2 4 2 4';

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** The boxes React Flow has the wanted nodes at, as one string so the
 *  overlay draws again only when one of them moves. */
function boxesKey(s: ReactFlowState, ids: readonly string[]): string {
  let out = '';
  for (const id of ids) {
    const n = s.nodeLookup.get(id);
    if (!n) {
      out += ';';
      continue;
    }
    const p = n.internals.positionAbsolute;
    out += `${p.x},${p.y},${n.measured?.width ?? n.width ?? 0},${n.measured?.height ?? n.height ?? 0};`;
  }
  return out;
}

function parseBoxes(ids: readonly string[], key: string): Map<string, Box> {
  const out = new Map<string, Box>();
  key.split(';').forEach((part, i) => {
    const id = ids[i];
    if (!id || !part) return;
    const [x, y, w, h] = part.split(',').map(Number) as [number, number, number, number];
    out.set(id, { x, y, w, h });
  });
  return out;
}

const centre = (b: Box) => ({ x: b.x + b.w / 2, y: b.y + b.h / 2 });

/** The path a link is drawn along, as the canvas draws it; a straight line
 *  between the two boxes where the link is not laid out (folded away). */
function stepPath(edge: TopoEdge | undefined, from: Box | undefined, to: Box | undefined): string | null {
  const lay = edge ? linkLayoutOf(edge.id) : undefined;
  if (edge && lay) {
    const d = (edge.data ?? {}) as Partial<LinkData>;
    return linkPath(d.pathType, lay, d.waypoints ?? [], d.curvature).path;
  }
  if (!from || !to) return null;
  const a = centre(from);
  const b = centre(to);
  return `M${a.x},${a.y}L${b.x},${b.y}`;
}

/** Where the arrow half-way along a path sits and the way it points. */
function arrowAt(path: string, forward: boolean): { x: number; y: number; deg: number } | null {
  const m = measurePath(path) as MeasuredStream;
  if (m.total <= 0) return null;
  const a = { x: 0, y: 0 };
  const b = { x: 0, y: 0 };
  if (!pointAlong(m, 0.48, a) || !pointAlong(m, 0.52, b)) return null;
  const deg = (Math.atan2(b.y - a.y, b.x - a.x) * 180) / Math.PI + (forward ? 0 : 180);
  return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, deg };
}

const midpoint = (path: string) => {
  const m = measurePath(path) as MeasuredStream;
  const at = { x: 0, y: 0 };
  return m.total > 0 && pointAlong(m, 0.5, at) ? at : null;
};

/** A badge pressed from the keyboard. Space is the canvas's "grab the
 *  diagram" key everywhere else on it, so a badge with focus takes Space
 *  and Enter for itself before the canvas hears them. */
const pressKeys = (open: () => void) => (e: React.KeyboardEvent) => {
  if (e.key !== ' ' && e.key !== 'Enter') return;
  e.preventDefault();
  e.stopPropagation();
  open();
};

/** The page's links but `kept` faded under the overlay. By the paint's own
 *  alpha, not `opacity`: an opacity on each of two thousand links made each
 *  a group of its own to paint on every frame of a pan, and one on the
 *  layer that holds them all had the whole layer painted again. */
const dimLinks = (kept: readonly string[]) =>
  `.react-flow__edge${kept.length === 0 ? '' : `:not(${kept.map((id) => `[data-id=${JSON.stringify(id)}]`).join(', ')})`} :is(path, line, polyline) { stroke-opacity: 0.3; fill-opacity: 0.3; }`;

export interface DiagnosisOverlayProps {
  /** Hops that stay folded, each on the chip of the fold that holds it. */
  onChip: ReadonlyMap<string, string>;
  /** Opens a fold that holds a hop, by its chip's node id. */
  onOpenFold: (chipId: string) => void;
}

export const DiagnosisOverlay = memo(function DiagnosisOverlay({ onChip, onOpenFold }: DiagnosisOverlayProps) {
  const diagnosis = useStore((s) => s.diagnosis);
  if (!diagnosis) return null;
  return <DiagnosisDrawn report={diagnosis.report} onChip={onChip} onOpenFold={onOpenFold} />;
});

function DiagnosisDrawn({ report, onChip, onOpenFold }: DiagnosisOverlayProps & { report: DiagnoseReport }) {
  const page = useStore((s) => activePage(s.doc));
  const ground = useStore((s) => groundFor(s.settings.canvasTheme, s.settings.ground));
  const reduceMotion = useStore((s) => s.settings.reduceMotion);
  const hover = useStore((s) => s.diagnosis?.hover ?? null);
  const openDrawer = useStore((s) => s.openDrawer);
  useLinkLayoutVersion();

  const legs = useMemo(() => legsOf(report), [report]);
  const path = useMemo<PathOverlay | null>(() => (report.path ? pathOverlay(page, report) : null), [page, report]);
  const marks = useMemo<FindingMarks | null>(() => (report.path ? null : findingMarks(report, page)), [page, report]);

  // Where each hop is drawn: on itself, or on the chip of a fold that holds it.
  const drawnAs = useCallback((id: string) => onChip.get(id) ?? id, [onChip]);
  const nodeIds = useMemo(() => {
    const ids = new Set<string>();
    for (const id of path?.nodeIds ?? marks?.nodeIds ?? []) ids.add(drawnAs(id));
    return [...ids];
  }, [path, marks, drawnAs]);
  const edgesById = useMemo(() => new Map(page.edges.map((e) => [e.id, e])), [page.edges]);
  const ends = useMemo(() => {
    const ids = new Set(nodeIds);
    for (const id of marks?.links.map((l) => l.edgeId) ?? []) {
      const e = edgesById.get(id);
      if (e) {
        ids.add(e.source);
        ids.add(e.target);
      }
    }
    return [...ids];
  }, [nodeIds, marks, edgesById]);
  const key = useFlowStore(useCallback((s: ReactFlowState) => boxesKey(s, ends), [ends]));
  const boxes = useMemo(() => parseBoxes(ends, key), [ends, key]);
  const boxOf = useCallback((id: string) => boxes.get(drawnAs(id)), [boxes, drawnAs]);
  // Marks keep their size on the screen however far out the view is, so a
  // badge on a page fitted to the window is still a thing to press.
  const scale = useFlowStore((s) => Math.max(1, Math.round(4 / s.transform[2]) / 4));

  const palette = canvasPalette(ground);
  const status = statusColors(ground);

  // The steps as drawn: their paths, whether the packet got there, and the
  // arrow along each.
  const steps = useMemo(
    () =>
      (path?.steps ?? []).map((s, i) => {
        const from = boxOf(s.from.nodeId);
        const to = boxOf(s.to.nodeId);
        const d = s.kind === 'link' ? stepPath(edgesById.get(s.edgeId), from, to) : stepPath(undefined, from, to);
        const forward = s.kind === 'link' ? s.forward : true;
        return { i, step: s, d, forward, arrow: d && s.kind === 'link' ? arrowAt(d, forward) : null, mid: d && s.kind === 'gap' ? midpoint(d) : null };
      }),
    // The layout's version is read above, so a link moved draws again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [path, boxOf, edgesById, key],
  );

  // The packet's own dots along each link it reached, and none of the
  // links' monitoring dots under them.
  const animated = !reduceMotion && steps.some((s) => s.step.kind === 'link' && s.step.reached && s.d);
  useEffect(() => {
    if (!path) return;
    setMutedDots(new Set(path.edgeIds));
    return () => setMutedDots(new Set());
  }, [path]);
  useEffect(() => {
    if (!animated) return;
    const ids: string[] = [];
    for (const s of steps) {
      if (s.step.kind !== 'link' || !s.step.reached || !s.d) continue;
      const id = `diag:${s.step.edgeId}:${s.step.leg}`;
      ids.push(id);
      setDots(id, { path: s.d, color: palette.pathTrace, duration: DOT_SECONDS, forward: s.forward, reverse: !s.forward });
    }
    return () => {
      for (const id of ids) setDots(id, null);
    };
  }, [animated, steps, palette.pathTrace]);

  // What the diagnosis is about stays lit and the rest of the page dims.
  const litKey = nodeIds.join('\u0000');
  useEffect(() => {
    const st = useStore.getState();
    if (st.highlightOwner !== 'diagnosis') return;
    st.setCanvasHighlight(nodeIds.length > 0 ? new Set(nodeIds) : null, 'diagnosis');
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [litKey]);
  const keptEdges = path ? path.edgeIds : (marks?.links.map((l) => l.edgeId) ?? []);

  const hoverNode = hover && path ? (path.legs[hover.leg]?.hopNodes[hover.hop] ?? null) : null;
  // One ring and one badge per box drawn: hops folded behind one chip are
  // marked once, for the worst of them.
  const marked = useMemo(() => (path ? badgeHops(path.hops, drawnAs) : []), [path, drawnAs]);
  const hoverAt = hoverNode ? drawnAs(hoverNode) : null;
  const vars = {
    '--diag-path': palette.pathTrace,
    '--diag-degraded': palette.pathDegraded,
    '--diag-break': status.down,
    '--diag-warning': status.warning,
    '--diag-info': status.unknown,
    '--diag-unreached': palette.linkNeutral,
    '--diag-scale': String(scale),
  } as React.CSSProperties;

  const badgeAt = (b: Box) => ({ left: b.x + b.w, top: b.y });

  return (
    <ViewportPortal>
      <style>{dimLinks(keptEdges)}</style>
      <div
        className="cv-diag"
        data-region="diagnosis-overlay"
        data-run={report.id}
        data-kind={path ? 'path' : 'findings'}
        data-animated={String(animated)}
        style={vars}
      >
        <svg className="cv-diag-lines" width={1} height={1} aria-hidden>
          {steps.map(({ i, step, d, arrow, mid }) =>
            !d ? null : step.kind === 'link' ? (
              <g key={i} className={`cv-diag-step${step.reached ? '' : ' is-unreached'}`} data-edge={step.edgeId} data-leg={step.leg} data-reached={String(step.reached)} data-forward={String(step.forward)}>
                <path d={d} className="cv-diag-link" strokeDasharray={step.reached ? undefined : UNREACHED_DASH} />
                {arrow && (
                  <path
                    className="cv-diag-arrow"
                    d="M-7,-6 L7,0 L-7,6 Z"
                    transform={`translate(${arrow.x},${arrow.y}) rotate(${arrow.deg}) scale(${scale})`}
                  />
                )}
              </g>
            ) : (
              <g key={i} className="cv-diag-gap" data-gap={`${step.from.nodeId}>${step.to.nodeId}`} data-leg={step.leg}>
                <path d={d} className="cv-diag-ghost" strokeDasharray={GAP_DASH} />
                {mid && (
                  <text x={mid.x} y={mid.y - 8 * scale} className="cv-diag-ghost-label" style={{ fontSize: 11 * scale }}>
                    {t('diagnose.map.notOnDiagram')}
                  </text>
                )}
              </g>
            ),
          )}
          {marked.map((h) => {
            const b = boxOf(h.nodeId);
            if (!b || (h.state !== 'break' && h.state !== 'degraded')) return null;
            const pad = 8 * scale;
            return (
              <rect
                key={`ring:${h.nodeId}`}
                className={`cv-diag-ring is-${h.state}`}
                data-node={h.nodeId}
                x={b.x - pad}
                y={b.y - pad}
                width={b.w + pad * 2}
                height={b.h + pad * 2}
                rx={h.state === 'break' ? (b.w + pad * 2) / 2 : 4}
              />
            );
          })}
          {marks?.links.map((m) => {
            const e = edgesById.get(m.edgeId);
            const d = stepPath(e, boxOf(e?.source ?? ''), boxOf(e?.target ?? ''));
            return d ? <path key={m.edgeId} d={d} className={`cv-diag-linkmark is-${m.severity}`} data-edge={m.edgeId} data-severity={m.severity} /> : null;
          })}
          {marks?.devices.map((m) => {
            const b = boxOf(m.nodeId);
            if (!b) return null;
            const pad = 8 * scale;
            return (
              <g key={`dev:${m.nodeId}`} className={`cv-diag-device is-${m.severity}`} data-node={m.nodeId} data-severity={m.severity}>
                <rect x={b.x - pad} y={b.y - pad} width={b.w + pad * 2} height={b.h + pad * 2} rx={6} />
                {m.severity === 'critical' && <rect x={b.x - pad * 1.6} y={b.y - pad * 1.6} width={b.w + pad * 3.2} height={b.h + pad * 3.2} rx={8} />}
              </g>
            );
          })}
          {marks?.notChecked.map((id) => {
            const b = boxOf(id);
            if (!b) return null;
            const c = centre(b);
            return <circle key={`nc:${id}`} className="cv-diag-unchecked" data-node={id} cx={c.x} cy={c.y} r={Math.max(b.w, b.h) / 2 + 10 * scale} />;
          })}
        </svg>

        {marked.map((h) => {
          const b = boxOf(h.nodeId);
          if (!b) return null;
          const name = legs[h.leg]?.hops[h.hop]?.device ?? '';
          const chip = onChip.get(h.nodeId);
          return (
            <span key={`b:${h.at}`} className="cv-diag-badge-at" style={badgeAt(b)}>
              <button
                type="button"
                className={`cv-diag-badge nodrag nopan is-${h.state}${hoverAt === h.at ? ' is-hover' : ''}`}
                data-hop={`${h.leg}:${h.hop}`}
                data-node={h.nodeId}
                data-state={h.state}
                aria-label={t('diagnose.map.hopLabel', { n: h.hop + 1, device: name, state: t(`diagnose.map.state.${h.state}`) })}
                title={t('diagnose.map.hopLabel', { n: h.hop + 1, device: name, state: t(`diagnose.map.state.${h.state}`) })}
                onClick={() => openDrawer({ kind: 'diagnoseHop', runId: report.id, leg: h.leg, hop: h.hop })}
                onKeyDown={pressKeys(() => openDrawer({ kind: 'diagnoseHop', runId: report.id, leg: h.leg, hop: h.hop }))}
              >
                <span>{h.state === 'break' ? '!' : h.hop + 1}</span>
              </button>
              {chip && (
                <button type="button" className="cv-diag-open-fold nodrag nopan" data-action="diagnosis-open-fold" data-chip={chip} onClick={() => onOpenFold(chip)} onKeyDown={pressKeys(() => onOpenFold(chip))}>
                  {t('diagnose.map.openFold')}
                </button>
              )}
            </span>
          );
        })}

        {marks?.devices.map((m) => {
          const b = boxOf(m.nodeId);
          if (!b) return null;
          return (
            <span key={`d:${m.nodeId}`} className="cv-diag-badge-at" style={badgeAt(b)}>
              <button
                type="button"
                className={`cv-diag-badge cv-diag-finding nodrag nopan is-${m.severity}`}
                data-node={m.nodeId}
                data-severity={m.severity}
                aria-label={t('diagnose.map.findingsLabel', { count: m.findings.length, severity: m.severity })}
                title={t('diagnose.map.findingsLabel', { count: m.findings.length, severity: m.severity })}
                onClick={() => openDrawer({ kind: 'diagnoseFinding', runId: report.id, findings: m.findings })}
                onKeyDown={pressKeys(() => openDrawer({ kind: 'diagnoseFinding', runId: report.id, findings: m.findings }))}
              >
                <span>{m.severity === 'critical' ? '!!' : m.severity === 'warning' ? '!' : 'i'}</span>
              </button>
            </span>
          );
        })}
        {marks?.links.map((m) => {
          const e = edgesById.get(m.edgeId);
          const d = stepPath(e, boxOf(e?.source ?? ''), boxOf(e?.target ?? ''));
          const at = d ? midpoint(d) : null;
          if (!at) return null;
          return (
            <span key={`l:${m.edgeId}`} className="cv-diag-badge-at" style={{ left: at.x, top: at.y }}>
              <button
                type="button"
                className={`cv-diag-badge cv-diag-finding nodrag nopan is-${m.severity}`}
                data-edge={m.edgeId}
                data-severity={m.severity}
                aria-label={t('diagnose.map.linkFindingsLabel', { count: m.findings.length, severity: m.severity })}
                title={t('diagnose.map.linkFindingsLabel', { count: m.findings.length, severity: m.severity })}
                onClick={() => openDrawer({ kind: 'diagnoseFinding', runId: report.id, findings: m.findings })}
                onKeyDown={pressKeys(() => openDrawer({ kind: 'diagnoseFinding', runId: report.id, findings: m.findings }))}
              >
                <span>{m.severity === 'critical' ? '!!' : m.severity === 'warning' ? '!' : 'i'}</span>
              </button>
            </span>
          );
        })}
        {marks?.notChecked.map((id) => {
          const b = boxOf(id);
          if (!b) return null;
          return (
            <span key={`n:${id}`} className="cv-diag-badge-at is-below" style={{ left: b.x + b.w / 2, top: b.y + b.h }}>
              <span className="cv-diag-unchecked-label" data-node={id}>{t('diagnose.map.notChecked')}</span>
            </span>
          );
        })}
        {marks?.cause && (() => {
          const c = marks.cause;
          let at: { left: number; top: number } | null = null;
          if (c.nodeId) {
            const b = boxOf(c.nodeId);
            if (b) at = { left: b.x, top: b.y };
          } else if (c.edgeId) {
            const e = edgesById.get(c.edgeId);
            const d = stepPath(e, boxOf(e?.source ?? ''), boxOf(e?.target ?? ''));
            const m = d ? midpoint(d) : null;
            if (m) at = { left: m.x - 24 * scale, top: m.y };
          }
          if (!at) return null;
          return (
            <span className="cv-diag-badge-at" style={at}>
              <button
                type="button"
                className="cv-diag-badge cv-diag-cause nodrag nopan"
                data-region="diagnosis-cause"
                data-node={c.nodeId ?? undefined}
                data-edge={c.edgeId ?? undefined}
                aria-label={t('diagnose.map.causeLabel', { title: report.causes[0]?.title ?? '' })}
                title={report.causes[0]?.title ?? ''}
                onClick={() => openDrawer({ kind: 'diagnoseFinding', runId: report.id, findings: [c.findingId] })}
                onKeyDown={pressKeys(() => openDrawer({ kind: 'diagnoseFinding', runId: report.id, findings: [c.findingId] }))}
              >
                <span>1</span>
              </button>
            </span>
          );
        })()}
      </div>
    </ViewportPortal>
  );
}
