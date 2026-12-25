/**
 * The map page of a diagnosis's PDF.
 *
 * Built from the project's document and the report alone, never from what
 * the canvas happens to show: the page that holds the break, or failing
 * that the most of what the report is about, drawn as it prints with the
 * report over it. A report opened from the history later gets the same
 * page. Vendor-safe draws built-in shapes in place of imported stencils.
 *
 * Pure, and it reads the document only: nothing of the diagnosis is
 * written into the project.
 */
import { t } from '../i18n';
import { renderDiagramSvg } from './diagram';
import { pagesFor, reportLegs } from './diagnosisOverlay';
import type { DiagnoseReport } from './ipc';
import { printedPage } from './printedPage';
import { formatTime } from './timeFormat';
import { vendorSafeNodes } from './thirdPartyArt';
import type { ProjectDocument } from '../state/store';
import type { ProjectMeta } from '../types/domain';

/** A4 landscape, in points: the PDF's own pages are A4. */
const SHEET = { width: 842, height: 595, margin: 28 };

export interface DiagnosisMapOptions {
  vendorSafe?: boolean;
  /** Injected so the output is deterministic in tests. */
  now?: Date;
}

/** The report drawn on its page, as one SVG; null where none of the
 *  devices it is about is drawn on any page. */
export function diagnosisMapSvg(
  doc: Pick<ProjectDocument, 'pages' | 'activePageId'>,
  meta: ProjectMeta,
  report: DiagnoseReport,
  options: DiagnosisMapOptions = {},
): string | null {
  const { legs, firstBreak } = reportLegs(report);
  const where = pagesFor(doc, legs, firstBreak);
  const page = where.pageId ? doc.pages.find((p) => p.id === where.pageId) : undefined;
  if (!page) return null;
  const printed = printedPage(page);
  return renderDiagramSvg({
    meta: { ...meta, name: t('diagnose.mapPage.title', { project: meta.name, run: formatTime(report.startedMs, 'utc', false), page: page.name }) },
    nodes: options.vendorSafe ? vendorSafeNodes(printed.nodes) : printed.nodes,
    edges: printed.edges,
    // The report is a record of its run, not of the network now: the
    // drawing carries no live status under it.
    nodeStatus: () => 'unknown',
    linkStatus: () => 'unknown',
    includeTitleBlock: true,
    legend: page.canvas.legendHidden !== true,
    nodeStyle: page.canvas.nodeStyle ?? 'glyph',
    lineJumps: page.canvas.lineJumps ?? true,
    glyphVariant: page.canvas.glyphVariant ?? 'outline',
    ink: page.canvas.inkHidden ? [] : page.canvas.ink,
    ground: 'light',
    page: SHEET,
    diagnosis: report,
    now: options.now,
    // A page of the report's own file, whose text says every time in UTC.
    timeFormat: 'utc',
  });
}
