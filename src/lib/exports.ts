import { cableScheduleMarkdown, type CableRow } from './cableSchedule';
import type { ProjectMeta } from '../types/domain';
import { DEFAULTS } from '../theme';
import type { EventRow, HealthStatus } from '../types/domain';
import { STATUS_LABEL } from '../types/domain';
import { bytesToBase64, utf8ToBase64 } from './base64';
import { isDesktop } from './ipc';
import { t } from '../i18n';
import { formatTime, type TimeFormat } from './timeFormat';

/**
 * Writes an export where the user asks for it.
 *
 * In the desktop app this opens the native save dialog and hands the chosen
 * path to the backend. The `<a download>` trick it replaces looked like it
 * worked, but it writes to the *process* working directory: fine when the
 * binary is launched from a terminal, and wrong when it is launched from a
 * desktop menu, where the working directory is `/` and the write fails with
 * nothing shown to the user.
 *
 * In a plain browser there is no backend and no dialog, so the anchor stays —
 * the browser's own download handling is the right behaviour there.
 *
 * Returns the path written, or null if the user cancelled.
 */
let refused: () => string | null = () => null;

/** Sets what is asked before any export: the reason it is refused, or null. */
export function setExportGuard(guard: () => string | null): void {
  refused = guard;
}

export async function saveExport(
  filename: string,
  content: string | Uint8Array,
  mime: string,
  /** The open project's export folder: when set, the file is written straight
   *  here and no dialog appears. Backups never use this folder, and this
   *  never touches theirs. It is never left out: what belongs to no open
   *  project, or to more than one, says null and is asked for. */
  folder: string | null | undefined,
): Promise<string | null> {
  // Asked before the save dialog, not after a place has been chosen.
  const why = refused();
  if (why) throw new Error(why);
  if (!isDesktop) {
    const blob = new Blob([content as BlobPart], { type: mime });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = filename;
    a.click();
    URL.revokeObjectURL(url);
    return filename;
  }

  // The page never names a path. Rust joins the chosen folder, or
  // shows the save dialog itself, and hands back a token one write spends —
  // so nothing a page could be made to send can write anywhere a person did
  // not just point. A chosen export folder is still a standing answer to
  // "where should this go", so it shows no dialog.
  const { ipc } = await import('./ipc');
  const target = await ipc.pickExportTarget(filename, folder);
  if (!target) return null;

  const contentsB64 =
    typeof content === 'string' ? utf8ToBase64(content) : bytesToBase64(content);
  const { invoke } = await import('@tauri-apps/api/core');
  await invoke('save_export', { token: target.token, contentsB64 });
  return target.path;
}

/**
 * A folder for the several files of one export, asked for once. Null when
 * the dialog was cancelled. Refused before the dialog where an export is
 * refused, as a single file's is.
 */
export async function pickFolderForExport(): Promise<string | null> {
  const why = refused();
  if (why) throw new Error(why);
  const { ipc } = await import('./ipc');
  return ipc.pickExportFolderPath();
}

/**
 * The moment a file is written, for its name: `2026-12-25-101523`, in this
 * machine's time. For exports whose content is one of many of its kind (an
 * answer, a filtered listing) and those of a record that is cleared or
 * trimmed, of which an earlier file may be the only copy: in an export
 * folder nobody is asked before a file of the same name is replaced.
 */
export function fileStamp(at: Date = new Date()): string {
  const two = (n: number) => String(n).padStart(2, '0');
  return `${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}-${two(at.getHours())}${two(at.getMinutes())}${two(at.getSeconds())}`;
}

export function slug(s: string): string {
  return s.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'project';
}

/**
 * A file name for each page of an export, in the pages' order, no two the
 * same.
 *
 * A page's name gives its file's where it has a letter or a digit a file
 * name keeps; a page named in another script is named by its place. A name
 * already given in this export is numbered. Pages whose names came to the
 * same thing ('Core' and 'core!', or any two with no Latin letter) used to
 * share one file name, and in an export folder each was written over the
 * one before it.
 */
export function pageFileNames(project: string, pages: string[], ext: string): string[] {
  if (pages.length <= 1) return pages.map(() => `${slug(project)}-diagram.${ext}`);
  const given = new Set<string>();
  return pages.map((name, i) => {
    const own = /[a-z0-9]/i.test(name) ? slug(name) : `page-${i + 1}`;
    let base = `${slug(project)}-${own}`;
    for (let n = 2; given.has(base); n += 1) base = `${slug(project)}-${own}-${n}`;
    given.add(base);
    return `${base}.${ext}`;
  });
}

/**
 * The largest canvas a page is drawn on for a PNG: a side, and pixels in
 * all. Browser engines refuse a canvas past a size of their own, or make it
 * and leave it blank; the size differs between them and is near 16,384 by
 * 16,384 pixels in all. Half that area is the bound here, which also holds
 * what the drawing takes in memory (four bytes a pixel) to about half a
 * gigabyte.
 */
export const PNG_MAX_SIDE = 16_384;
export const PNG_MAX_PIXELS = 16_384 * 8_192;

/**
 * The scale a drawing of this size is rasterised at: the one asked for
 * where the picture stays inside the bound, and otherwise the largest that
 * does.
 */
export function pngScale(width: number, height: number, wanted: number): number {
  if (!(width > 0) || !(height > 0)) return wanted;
  const bySide = PNG_MAX_SIDE / Math.max(width, height);
  const byArea = Math.sqrt(PNG_MAX_PIXELS / (width * height));
  return Math.min(wanted, bySide, byArea);
}

/** A scale as it is said to a person: `1.4`, or `0.35` below one. */
export function scaleText(scale: number): string {
  const places = scale < 1 ? 100 : 10;
  // Rounded down: the file is never said to be sharper than it is.
  return String(Math.floor(scale * places) / places);
}

/**
 * The PNG inside what a canvas gave. A canvas the engine could not draw
 * gives `data:,` in place of a picture; that is an error here, so an empty
 * file is never written and called saved.
 */
export function pngBytes(dataUrl: string): Uint8Array {
  const comma = dataUrl.indexOf(',');
  const body = dataUrl.startsWith('data:image/png') && comma >= 0 ? dataUrl.slice(comma + 1) : '';
  if (!body) throw new Error(t('export.pngTooLarge'));
  return Uint8Array.from(atob(body), (c) => c.charCodeAt(0));
}

export interface PngFile {
  bytes: Uint8Array;
  /** Pixels per unit of the drawing the file was made at: the scale asked
   *  for, or less where the page is too large for it. */
  scale: number;
}

/** Rasterise the SVG in a canvas, as the bytes of a PNG.
 *  `scale` is pixels per unit of the drawing: 2 by default, 3 for a sharper
 *  file (Blueprint Classic's, which is meant for documents). A page too
 *  large for it is drawn at the largest scale that fits. */
export async function svgToPng(svg: string, scale = 2): Promise<PngFile> {
  const img = new Image();
  const url = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  await new Promise((resolve, reject) => {
    img.onload = resolve;
    img.onerror = () => reject(new Error('The diagram could not be rasterised.'));
    img.src = url;
  });
  const fit = pngScale(img.width, img.height, scale);
  const canvas = document.createElement('canvas');
  canvas.width = Math.max(1, Math.floor(img.width * fit));
  canvas.height = Math.max(1, Math.floor(img.height * fit));
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Canvas rendering is unavailable.');
  ctx.fillStyle = DEFAULTS.exportPaper;
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  // The bound is a margin, not a promise: a canvas the engine made and
  // could not back takes no paint, so the paper just laid is read back.
  let painted: boolean;
  try {
    painted = ctx.getImageData(0, 0, 1, 1).data[3] !== 0;
  } catch {
    painted = false;
  }
  if (!painted) throw new Error(t('export.pngTooLarge'));
  ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
  return { bytes: pngBytes(canvas.toDataURL('image/png')), scale: fit };
}

export interface ReportInput {
  meta: ProjectMeta;
  events: EventRow[];
  counts: Record<HealthStatus, number>;
  nodeCount: number;
  linkCount: number;
  sessionStart: number | null;
  sessionEnd: number | null;
  /** The cable schedule, when the project has links to list. */
  cables?: CableRow[];
  /** Each page's drawing, embedded in the file as an image, so the
   *  report is one file that still shows the network when it is sent on. */
  diagrams?: { name: string; svg: string }[];
  /** How the report's times are written: the Times setting. A report
   *  built with none uses the 24-hour clock in the machine's zone. */
  timeFormat?: TimeFormat;
}

export function buildMarkdownReport(r: ReportInput): string {
  const line = (k: string, v: string) => `| ${k} | ${v} |`;
  const when = (ms: number) => formatTime(ms, r.timeFormat ?? 'local-24');
  const transitions = r.events
    .filter((e) => e.eventType === 'transition')
    .slice()
    .sort((a, b) => a.timestampMs - b.timestampMs);

  return `# Validation report — ${r.meta.name}

| Field | Value |
| --- | --- |
${line('Customer', r.meta.customer || '—')}
${line('Site', r.meta.site || '—')}
${line('Change ticket', r.meta.ticket || '—')}
${line('Engineer', r.meta.engineer || '—')}
${line('Report generated', when(Date.now()))}
${line('Session started', r.sessionStart ? when(r.sessionStart) : 'not recorded')}
${line('Session ended', r.sessionEnd ? when(r.sessionEnd) : 'still running or not recorded')}

## Objects

- Nodes: ${r.nodeCount}
- Links: ${r.linkCount}

## Status summary at export

| Status | Count |
| --- | --- |
${Object.entries(r.counts)
  .map(([k, v]) => `| ${STATUS_LABEL[k as HealthStatus]} | ${v} |`)
  .join('\n')}

## State transitions (${transitions.length})

| Time | Object | Change | Probe | Target | RTT | Details |
| --- | --- | --- | --- | --- | --- | --- |
${
  transitions.length === 0
    ? '| — | — | — | — | — | — | No transitions recorded |'
    : transitions
        .map(
          (e) =>
            `| ${when(e.timestampMs)} | ${e.objectType} ${e.objectName} | ${
              e.previousStatus ?? '?'
            } → ${e.currentStatus ?? '?'} | ${e.probeType ?? '—'} | ${e.target ?? '—'} | ${
              e.rttMs != null ? `${e.rttMs.toFixed(0)} ms` : '—'
            } | ${e.message.replace(/\|/g, '\\|')} |`,
        )
        .join('\n')
}

${
  r.diagrams?.length
    ? `
## Diagrams

${r.diagrams.map((d) => `### ${d.name.replace(/[\r\n]+/g, ' ')}\n\n![${d.name.replace(/[[\]\r\n]/g, ' ')}](data:image/svg+xml;base64,${utf8ToBase64(d.svg)})`).join('\n\n')}
`
    : ''
}
${
  r.cables
    ? `
## Cable schedule (${r.cables.length})

${cableScheduleMarkdown(r.cables)}
`
    : ''
}
---

**How to read this report.** Every result above was produced by a check run from
the machine where Corelens was running. A healthy result proves that
host could reach the configured target with the configured method at that
moment. It does not prove that every drawn link in the path is healthy, and it
does not prove end-to-end application traffic. Link states follow the health
rule chosen for each link, shown in the project file.
`;
}
