import { cableScheduleMarkdown, type CableRow } from './cableSchedule';
import type { ProjectMeta } from '../types/domain';
import { DEFAULTS } from '../theme';
import type { EventRow, HealthStatus } from '../types/domain';
import { STATUS_LABEL } from '../types/domain';
import { bytesToBase64, utf8ToBase64 } from './base64';
import { isDesktop } from './ipc';

/** Joins a folder and a filename with whichever separator the folder uses. */
export function joinPath(folder: string, filename: string): string {
  const sep = folder.includes('\\') && !folder.includes('/') ? '\\' : '/';
  return folder.endsWith(sep) ? `${folder}${filename}` : `${folder}${sep}${filename}`;
}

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
  /** When set, the file is written straight here and no dialog appears.
   *  Backups never use this folder, and this never touches theirs. */
  folder?: string | null,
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

/** Rasterise the SVG in a canvas. Returns a PNG data URL. */
/** `scale` is pixels per unit of the drawing: 2 by default, 3 for a sharper
 *  file (Blueprint Classic's, which is meant for documents). */
export async function svgToPng(svg: string, scale = 2): Promise<string> {
  const img = new Image();
  const url = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  await new Promise((resolve, reject) => {
    img.onload = resolve;
    img.onerror = () => reject(new Error('The diagram could not be rasterised.'));
    img.src = url;
  });
  const canvas = document.createElement('canvas');
  canvas.width = img.width * scale;
  canvas.height = img.height * scale;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Canvas rendering is unavailable.');
  ctx.fillStyle = DEFAULTS.exportPaper;
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
  return canvas.toDataURL('image/png');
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
}

export function buildMarkdownReport(r: ReportInput): string {
  const line = (k: string, v: string) => `| ${k} | ${v} |`;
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
${line('Report generated', new Date().toLocaleString())}
${line('Session started', r.sessionStart ? new Date(r.sessionStart).toLocaleString() : 'not recorded')}
${line('Session ended', r.sessionEnd ? new Date(r.sessionEnd).toLocaleString() : 'still running or not recorded')}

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
            `| ${new Date(e.timestampMs).toLocaleTimeString()} | ${e.objectType} ${e.objectName} | ${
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
