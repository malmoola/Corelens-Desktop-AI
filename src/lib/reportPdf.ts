/**
 * A report as pages, for a PDF: title page, summary, the drawings,
 * the device and port inventory, the cable schedule, how every check is set
 * up and what it found, what changed, and an appendix.
 *
 * Each page is an A4 SVG, laid out here and turned into one PDF by the same
 * writer the diagram export uses, so text stays text. Laying out in SVG means
 * nothing wraps by itself: text is broken by an estimate of its width (the
 * `fit` rule the diagram uses), tables break across pages with their header
 * repeated, and a drawing gets a page of its own, scaled to fit.
 *
 * The four templates are choices of section and wording for the four
 * reports engineers are asked for most; every section can still be switched
 * on or off before the report is made.
 */
import { fit } from './diagram';
import type { CableRow } from './cableSchedule';
import type { DiffRow } from './runDiff';
import type { AsBuiltGroup } from './ipc';
import type { HealthStatus, ProjectMeta } from '../types/domain';
import { STATUS_LABEL } from '../types/domain';
import { t } from '../i18n';
import type { BaselineReportRow } from './baselines';
import { beforeAfterSummary, captureResult, hunkText, kindLabel, nothingShared, partStatusText, runLine, type BackupChecksView, type BeforeAfterModel } from './beforeAfterDoc';
import { hunkPath, hunkRange, limitHunks } from './configDiff';

export type ReportSection = 'summary' | 'diagrams' | 'devices' | 'ports' | 'cables' | 'probes' | 'results' | 'diffs' | 'backupCompare' | 'backupChecks' | 'baselines' | 'addressing' | 'configSummary' | 'citations' | 'appendix';

/** The sections read from a collection run's as-built rather than from the
 *  drawing. */
export const AS_BUILT_SECTIONS: readonly ReportSection[] = ['addressing', 'configSummary', 'citations'];

export const SECTION_LABEL: Record<ReportSection, string> = {
  summary: 'Summary',
  diagrams: 'Diagrams',
  devices: 'Device inventory',
  ports: 'Port inventory',
  cables: 'Cable schedule',
  probes: 'Check configuration',
  results: 'Results',
  diffs: 'Changes',
  backupCompare: t('report.section.backupCompare'),
  backupChecks: t('report.section.backupChecks'),
  baselines: 'Golden configurations',
  addressing: 'Addressing',
  configSummary: 'Configuration summary',
  citations: 'Citations',
  appendix: 'Appendix',
};

export interface ReportTemplate {
  id: 'baseline' | 'verification' | 'monthly' | 'handover' | 'asbuilt';
  name: string;
  purpose: string;
  sections: ReportSection[];
}

export const REPORT_TEMPLATES: ReportTemplate[] = [
  {
    id: 'baseline',
    name: 'Pre-change baseline',
    purpose: 'The network as it stands before the change: every device, port, cable and check, and what each check finds now, to compare against afterwards.',
    sections: ['summary', 'diagrams', 'devices', 'ports', 'cables', 'probes', 'results', 'appendix'],
  },
  {
    id: 'verification',
    name: 'Post-change verification',
    purpose: 'Whether the change left the network as it should be: what every check finds now, and what is different since the previous validation session and crawl.',
    sections: ['summary', 'diagrams', 'results', 'diffs', 'backupCompare', 'backupChecks', 'baselines', 'cables', 'appendix'],
  },
  {
    id: 'monthly',
    name: 'Monthly health',
    purpose: 'How the network has been running: availability and response time for every check, what is down or degraded, and what changed between the last two sessions and crawls.',
    sections: ['summary', 'results', 'diffs', 'devices', 'appendix'],
  },
  {
    id: 'handover',
    name: 'New-site handover',
    purpose: 'Everything the team taking over the site needs: the drawings, every device with its serial and location, every port and cable, and every check that watches them.',
    sections: ['summary', 'diagrams', 'devices', 'ports', 'cables', 'probes', 'appendix'],
  },
  {
    id: 'asbuilt',
    name: 'As-built',
    purpose: 'The network as a collection run found it: the run\'s topology, every device, its addresses, subnets and gateways, a summary of its configuration, and for every row the command and time it was read from.',
    sections: ['summary', 'diagrams', 'devices', 'addressing', 'configSummary', 'citations', 'appendix'],
  },
];

/** One table of a run's as-built, worded: each row with the numbers of the
 *  citations it rests on (`cited`) and those citations in full (`source`). */
export interface AsBuiltSectionView {
  key: string;
  group: AsBuiltGroup;
  title: string;
  device: string | null;
  columns: string[];
  rows: { cells: string[]; cited: string; source: string }[];
  /** What it says where it has no rows. */
  empty: string;
  /** Each table a device holds nothing in, and why. */
  gaps: { device: string; table: string; why: string }[];
  /** The line that stands in for a withheld part. */
  withheld: string | null;
}

/** A collection run's as-built, as the report and the workbook print it. */
export interface AsBuiltView {
  /** The run's name in a record read elsewhere: when it began, in UTC. */
  run: string;
  runLine: string;
  totals: string;
  /** Whose clock the times are. */
  times: string;
  /** "As collected at <time>", stamped on the run's diagram. */
  stamp: string;
  sections: AsBuiltSectionView[];
  citations: { n: number; device: string; command: string; line: string; when: string; handle: string }[];
  citationsWithheld: string | null;
}

export interface ReportInput {
  meta: ProjectMeta;
  template: ReportTemplate;
  sections: readonly ReportSection[];
  generatedAt: Date;
  statusCounts: Record<HealthStatus, number>;
  linkCount: number;
  /** `stamp` is printed under the drawing's name: when what it shows was
   *  collected. */
  diagrams: { name: string; svg: string; stamp?: string }[];
  devices: { name: string; type: string; address: string; model: string; serial: string; location: string; status: string }[];
  ports: { device: string; port: string; status: string; speed: string; vlan: string; errors: string }[];
  cables: CableRow[];
  probes: { object: string; name: string; kind: string; target: string; every: string; thresholds: string; enabled: string }[];
  results: { object: string; name: string; status: string; rtt: string; availability: string; last: string }[];
  /** What the Results are of: the period their availability is over, and
   *  whether checks were running when the report was made. */
  resultsNote?: string;
  transitions: { time: string; object: string; change: string; detail: string }[];
  /** `note` says what was compared; `notCompared` that nothing was, and the
   *  note why, where a table of no rows would read as nothing changed. */
  diffs: { title: string; rows: DiffRow[]; note?: string; notCompared?: boolean }[];
  /** Each device's newest configuration against its group's golden
   *  configuration, the differing first, with the lines that differ. Every
   *  line was scrubbed of secrets before it was compared. */
  baselines?: BaselineReportRow[];
  /** Two backup runs compared, every line masked; absent where no pair
   *  was chosen, and the section says so. */
  beforeAfter?: BeforeAfterModel;
  /** The Backups tab's checks on the after run of that pair, masked. */
  backupChecks?: BackupChecksView;
  /** The collection run the as-built sections are read from; absent where
   *  none was chosen, and those sections say so. */
  asBuilt?: AsBuiltView;
  /** A summary a model wrote, printed in the Summary under `label`. A
   *  report carrying one is made only once the engineer has ticked that
   *  they read it (`reviewed`). */
  modelSummary?: ModelSummaryView;
}

/** A model's summary as the report prints it. */
export interface ModelSummaryView {
  /** "Written by <model>; every sentence cites evidence; read before sending." */
  label: string;
  /** What it was not written from, where anything was left out. */
  notes: string[];
  sentences: { text: string; handles: string[] }[];
  reviewed: boolean;
}

/** A model's summary goes to a customer only once the engineer has read it. */
export function refuseUnread(summary: ModelSummaryView | undefined): void {
  if (summary && !summary.reviewed) throw new Error(t('modelSummary.unread'));
}

/** An evidence handle as the grounding check finds one: `ev:` at the start
 *  of a word, up to its twelve-digit hash. */
const HANDLE = '(?<![\\w-])ev:[^\\s"\'`[\\](){}<>,;|*\\\\]*/[0-9a-f]{12}(?![A-Za-z0-9])';
/** Handles in square brackets or parentheses, with whatever else is there. */
const ENCLOSED = new RegExp(String.raw`\s*(?:\[[^\]]*${HANDLE}[^\]]*\]|\([^)]*${HANDLE}[^)]*\))`, 'g');
/** Handles written bare, one or a list of them. */
const BARE = new RegExp(String.raw`(?:\s*,?\s*${HANDLE})+`, 'g');

/** A sentence with the handles it cites taken out, however they were
 *  written, and `marks` put at its end, before its full stop. */
export function citedSentence(text: string, marks: string): string {
  const bare = text.replace(ENCLOSED, '').replace(BARE, '').trim();
  if (!marks) return bare;
  const stop = /[.!?]$/.test(bare) ? bare.slice(-1) : '';
  return `${stop ? bare.slice(0, -1) : bare} [${marks}]${stop}`;
}

const W = 595;
const H = 842;
const M = 42;
const INNER = W - M * 2;
const ACCENT = '#0b5f73';
const INK = '#17202a';
const DIM = '#5b6773';
const RULE = '#d5dbe1';
const FAINT = '#f2f5f7';

const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

/** Words broken into lines that fit `width` at `size`. */
export function wrap(text: string, width: number, size: number): string[] {
  const max = Math.max(4, Math.floor(width / (size * 0.52)));
  const lines: string[] = [];
  for (const para of text.split('\n')) {
    let line = '';
    for (const word of para.split(/\s+/).filter(Boolean)) {
      const candidate = line ? `${line} ${word}` : word;
      if (candidate.length <= max) line = candidate;
      else {
        if (line) lines.push(line);
        line = word.length > max ? fit(word, width, size * 0.95) : word;
      }
    }
    lines.push(line);
  }
  return lines;
}

interface Column {
  title: string;
  /** Share of the page width. */
  width: number;
  align?: 'left' | 'right';
}

class Pages {
  private pages: string[][] = [];
  private y = 0;
  private section = '';

  constructor(private title: string) {}

  newPage(section = this.section) {
    this.section = section;
    this.pages.push([]);
    this.y = M + 34;
  }

  private get body() {
    return this.pages[this.pages.length - 1]!;
  }

  private room(h: number) {
    if (this.pages.length === 0 || this.y + h > H - M - 24) this.newPage();
  }

  push(markup: string) {
    this.body.push(markup);
  }

  text(t: string, opts: { size?: number; weight?: number; colour?: string; gap?: number; indent?: number } = {}) {
    const size = opts.size ?? 9;
    const lh = size * 1.45;
    for (const line of wrap(t, INNER - (opts.indent ?? 0), size)) {
      this.room(lh);
      this.body.push(`<text x="${M + (opts.indent ?? 0)}" y="${(this.y + size).toFixed(1)}" font-size="${size}" font-weight="${opts.weight ?? 400}" fill="${opts.colour ?? INK}">${esc(line)}</text>`);
      this.y += lh;
    }
    this.y += opts.gap ?? 4;
  }

  heading(t: string) {
    this.room(60);
    this.y += 6;
    this.body.push(`<text x="${M}" y="${this.y + 15}" font-size="15" font-weight="700" fill="${INK}">${esc(t)}</text>`);
    this.body.push(`<rect x="${M}" y="${this.y + 21}" width="28" height="2.5" fill="${ACCENT}"/>`);
    this.y += 34;
  }

  subheading(t: string) {
    this.room(40);
    this.body.push(`<text x="${M}" y="${this.y + 11}" font-size="11" font-weight="700" fill="${INK}">${esc(t)}</text>`);
    this.y += 20;
  }

  table(columns: Column[], rows: string[][], empty: string) {
    if (rows.length === 0) {
      this.text(empty, { colour: DIM });
      return;
    }
    const size = 7.5;
    const rowH = 14;
    const xs: number[] = [];
    let x = M;
    for (const c of columns) {
      xs.push(x);
      x += c.width * INNER;
    }
    const lineH = 9;
    /** A cell's text on as many lines as its column takes, cut nowhere:
     *  words are kept whole where they fit, and a word too long for the
     *  column (an address, a port's full name) goes on to the next line.
     *  A cell used to be cut to one line and ended in an ellipsis, with
     *  the rest of it nowhere in the report. */
    const linesOf = (value: string, i: number): string[] => {
      const max = Math.max(1, Math.floor((columns[i]!.width * INNER - 6) / (size * 0.55)));
      const lines: string[] = [];
      let line = '';
      for (const word of String(value ?? '').split(/\s+/).filter(Boolean)) {
        let rest = word;
        if (line && `${line} ${rest}`.length <= max) {
          line = `${line} ${rest}`;
          continue;
        }
        if (line) lines.push(line);
        while (rest.length > max) {
          lines.push(rest.slice(0, max));
          rest = rest.slice(max);
        }
        line = rest;
      }
      lines.push(line);
      return lines;
    };
    const cell = (lines: string[], i: number, weight: number, colour: string) => {
      const c = columns[i]!;
      const tx = c.align === 'right' ? xs[i]! + c.width * INNER - 3 : xs[i]! + 3;
      return lines
        .map((line, k) => `<text x="${tx.toFixed(1)}" y="${(this.y + 9.8 + k * lineH).toFixed(1)}" font-size="${size}" font-weight="${weight}" fill="${colour}"${c.align === 'right' ? ' text-anchor="end"' : ''}>${esc(line)}</text>`)
        .join('');
    };
    const header = () => {
      this.body.push(`<rect x="${M}" y="${this.y}" width="${INNER}" height="${rowH}" fill="${FAINT}"/>`);
      this.body.push(columns.map((c, i) => cell([fit(c.title, c.width * INNER - 6, size)], i, 700, DIM)).join(''));
      this.y += rowH;
    };
    this.room(rowH * 3);
    header();
    rows.forEach((r) => {
      const cells = r.map((v, i) => linesOf(v, i));
      // As tall as its tallest cell.
      const tall = rowH + (Math.max(1, ...cells.map((c) => c.length)) - 1) * lineH;
      if (this.y + tall > H - M - 24) {
        this.newPage();
        header();
      }
      this.body.push(cells.map((lines, i) => cell(lines, i, 400, INK)).join(''));
      this.body.push(`<line x1="${M}" x2="${M + INNER}" y1="${this.y + tall}" y2="${this.y + tall}" stroke="${RULE}" stroke-width="0.5"/>`);
      this.y += tall;
    });
    this.y += 10;
  }

  /** Lines set as they are, in a fixed-width face, spaces kept: a
   *  configuration's indentation is part of what it says. A line too long
   *  for the page goes on to the next. */
  code(lines: { text: string; colour?: string }[], size = 7) {
    const lh = size * 1.4;
    const max = Math.max(8, Math.floor(INNER / (size * 0.6)));
    for (const { text, colour } of lines) {
      const pieces: string[] = [];
      for (let i = 0; i === 0 || i < text.length; i += max) pieces.push(text.slice(i, i + max));
      for (const piece of pieces) {
        this.room(lh);
        this.body.push(`<text x="${M}" y="${(this.y + size).toFixed(1)}" font-size="${size}" font-family="Consolas, 'DejaVu Sans Mono', 'Liberation Mono', monospace" xml:space="preserve" fill="${colour ?? INK}">${esc(piece)}</text>`);
        this.y += lh;
      }
    }
    this.y += 4;
  }

  /** A drawing on a page of its own, scaled to fit under its name and the
   *  stamp saying when what it shows was collected. */
  drawing(name: string, svg: string, stamp?: string) {
    this.newPage();
    this.body.push(`<text x="${M}" y="${this.y + 13}" font-size="13" font-weight="700" fill="${INK}">${esc(name)}</text>`);
    if (stamp) this.body.push(`<text x="${M + INNER}" y="${this.y + 13}" font-size="9" fill="${DIM}" text-anchor="end">${esc(stamp)}</text>`);
    const top = this.y + 24;
    const box = { w: INNER, h: H - M - 24 - top };
    const root = svg.replace(/^<\?xml[^>]*\?>\s*/, '');
    const width = Number(/<svg[^>]*\swidth="([\d.]+)"/.exec(root)?.[1] ?? 800);
    const height = Number(/<svg[^>]*\sheight="([\d.]+)"/.exec(root)?.[1] ?? 600);
    const scale = Math.min(box.w / width, box.h / height);
    const w = width * scale;
    const h = height * scale;
    // The drawing's own viewBox keeps its coordinates; only its box on this
    // page changes.
    const placed = root.replace(/<svg([^>]*?)\swidth="[\d.]+"\s+height="[\d.]+"/, `<svg$1 x="${(M + (box.w - w) / 2).toFixed(1)}" y="${top.toFixed(1)}" width="${w.toFixed(1)}" height="${h.toFixed(1)}"`);
    this.body.push(`<rect x="${M - 0.5}" y="${top - 0.5}" width="${box.w + 1}" height="${box.h + 1}" fill="none" stroke="${RULE}"/>`);
    this.body.push(placed);
    this.y = H;
  }

  finish(cover: string): string[] {
    const total = this.pages.length + 1;
    const frame = (inner: string, n: number) =>
      `<?xml version="1.0" encoding="UTF-8"?>\n<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" font-family="Segoe UI, Roboto, Helvetica, Arial, sans-serif">` +
      `<rect width="${W}" height="${H}" fill="#ffffff"/>` +
      (n > 1
        ? `<text x="${M}" y="${M}" font-size="8" fill="${DIM}">${esc(this.title)}</text><line x1="${M}" x2="${W - M}" y1="${M + 8}" y2="${M + 8}" stroke="${RULE}" stroke-width="0.6"/>` +
          `<text x="${W - M}" y="${H - M + 10}" font-size="8" fill="${DIM}" text-anchor="end">Page ${n} of ${total}</text>`
        : '') +
      inner +
      '</svg>';
    return [frame(cover, 1), ...this.pages.map((p, i) => frame(p.join(''), i + 2))];
  }
}

/** Changed lines of one part printed in a report; the saved comparison
 *  holds them all. */
const REPORT_DIFF_LINES = 80;

const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

export function reportPages(r: ReportInput): string[] {
  refuseUnread(r.modelSummary);
  const on = (s: ReportSection) => r.sections.includes(s);
  const run = r.asBuilt;
  // The as-built's inventory and diagram are the run's, not the drawing's.
  const fromRun = r.template.id === 'asbuilt' && !!run;
  // Rows cite numbers only where the Citations section lists them; without
  // it, or where it was withheld, each row carries its sources in full.
  const numbered = on('citations') && !!run && !run.citationsWithheld;
  const title = `${r.template.name} — ${r.meta.name}`;
  const doc = new Pages(title);
  // Fixed on purpose, whatever the Times setting: the report is a record
  // sent on and read in other zones, so it says UTC and means it.
  const when = r.generatedAt.toISOString().slice(0, 16).replace('T', ' ') + ' UTC';

  // Title page.
  const details = [
    ['Customer', r.meta.customer], ['Site', r.meta.site], ['Change', r.meta.ticket], ['Engineer', r.meta.engineer], [t('report.run'), r.asBuilt?.run], ['Generated', when],
  ].filter(([, v]) => v);
  const purpose = wrap(r.template.purpose, INNER - 20, 11);
  const contents = r.sections.map((s) => SECTION_LABEL[s]);
  const cover =
    `<rect x="0" y="0" width="${W}" height="250" fill="${ACCENT}"/>` +
    `<text x="${M}" y="120" font-size="12" font-weight="600" fill="#cfe6ec" letter-spacing="1.2">${esc(r.template.name.toUpperCase())}</text>` +
    `<text x="${M}" y="160" font-size="28" font-weight="700" fill="#ffffff">${esc(fit(r.meta.name, INNER, 28))}</text>` +
    `<text x="${M}" y="190" font-size="11" fill="#e2f0f3">${esc(fit([r.meta.customer, r.meta.site].filter(Boolean).join(' · '), INNER, 11))}</text>` +
    purpose.map((l, i) => `<text x="${M}" y="${300 + i * 17}" font-size="11" fill="${INK}">${esc(l)}</text>`).join('') +
    details.map(([k, v], i) => `<text x="${M}" y="${380 + purpose.length * 17 + i * 18}" font-size="10" fill="${DIM}">${esc(k!)}</text><text x="${M + 90}" y="${380 + purpose.length * 17 + i * 18}" font-size="10" fill="${INK}">${esc(fit(v!, INNER - 90, 10))}</text>`).join('') +
    `<text x="${M}" y="${H - M - 14 * contents.length - 12}" font-size="9" font-weight="700" fill="${DIM}">CONTENTS</text>` +
    contents.map((c, i) => `<text x="${M}" y="${H - M - 14 * (contents.length - i) + 4}" font-size="9" fill="${INK}">${esc(c)}</text>`).join('');

  const devicesDown = r.results.filter((x) => x.status === STATUS_LABEL.down);
  const degraded = r.results.filter((x) => x.status === STATUS_LABEL.warning);

  if (on('summary')) {
    doc.newPage(SECTION_LABEL.summary);
    doc.heading('Summary');
    if (!fromRun) doc.text(`${count(r.devices.length, 'device')}, ${count(r.linkCount, 'link')}, ${count(r.diagrams.length, 'page')} of drawings and ${count(r.probes.length, 'check')}.`, { size: 10 });
    const states = (Object.keys(r.statusCounts) as HealthStatus[]).filter((k) => r.statusCounts[k] > 0);
    doc.text(states.length ? `Status when the report was made: ${states.map((k) => `${r.statusCounts[k]} ${STATUS_LABEL[k].toLowerCase()}`).join(', ')}.` : 'No object had a status when the report was made.', { size: 10 });
    if (devicesDown.length || degraded.length) {
      doc.subheading('Needs attention');
      doc.table(
        [{ title: 'Object', width: 0.3 }, { title: 'Check', width: 0.3 }, { title: 'Status', width: 0.15 }, { title: 'Last result', width: 0.25 }],
        [...devicesDown, ...degraded].map((x) => [x.object, x.name, x.status, x.last]),
        '',
      );
    } else if (r.results.length) {
      doc.text('Every check was healthy or not yet run.', { colour: DIM });
    }
    const worse = r.diffs.flatMap((d) => d.rows).filter((x) => x.tone === 'worse').length;
    if (on('diffs') && r.diffs.some((d) => !d.notCompared)) doc.text(`${count(worse, 'change')} for the worse since the previous run.`, { size: 10 });
    // Why every status may read as not checked, and what the results are of.
    if (r.resultsNote) doc.text(r.resultsNote, { colour: DIM });
    if (run) {
      doc.text(run.runLine, { size: 10 });
      doc.text(run.totals, { size: 10 });
    }
    if (r.modelSummary) {
      // Each sentence cites the facts it rests on: by their numbers where
      // the Citations section lists them, by their handles where not.
      const numberOf = new Map((numbered ? run?.citations ?? [] : []).map((c) => [c.handle, c.n]));
      doc.subheading(t('modelSummary.heading'));
      doc.text(r.modelSummary.label, { colour: ACCENT });
      for (const note of r.modelSummary.notes) doc.text(note, { size: 9 });
      for (const s of r.modelSummary.sentences) {
        const marks = s.handles.map((h) => numberOf.get(h)?.toString() ?? h).join(', ');
        doc.text(citedSentence(s.text, marks), { size: 10 });
      }
    }
  }

  if (on('diagrams')) for (const d of r.diagrams) doc.drawing(`Diagram — ${d.name}`, d.svg, d.stamp);

  /** One part of the run's as-built: its rows with their citations, or why
   *  it has none, then each table a device holds nothing in and why. */
  const part = (p: AsBuiltSectionView, titled: boolean) => {
    if (titled) doc.subheading(p.title);
    if (p.withheld) {
      doc.text(p.withheld, { colour: DIM });
      return;
    }
    if (p.rows.length === 0) doc.text(p.empty, { colour: DIM });
    else {
      // Each column as wide as what it holds asks, within limits, so a
      // serial or an address of a wide table is not broken in two.
      const cited = numbered ? 0.1 : 0.34;
      const asks = p.columns.map((title, i) => Math.max(Math.min(title.length, 10), 4, ...p.rows.map((row) => Math.min((row.cells[i] ?? '').length, 24))));
      const total = asks.reduce((a, b) => a + b, 0);
      doc.table(
        [...p.columns.map((title, i) => ({ title, width: ((1 - cited) * asks[i]!) / total })), { title: t(numbered ? 'asbuilt.cited' : 'asbuilt.source'), width: cited }],
        p.rows.map((row) => [...row.cells, numbered ? row.cited : row.source]),
        '',
      );
    }
    if (p.gaps.length) {
      doc.text(t('asbuilt.gapsHeading'), { colour: DIM });
      doc.table(
        [{ title: t('asbuilt.col.device'), width: 0.22 }, { title: t('asbuilt.col.table'), width: 0.2 }, { title: t('asbuilt.col.why'), width: 0.58 }],
        p.gaps.map((g) => [g.device, g.table, g.why]),
        '',
      );
    }
  };
  const runParts = (group: AsBuiltGroup) => {
    if (!run) {
      doc.text(t('asbuilt.noRun'), { colour: DIM });
      return;
    }
    doc.text(run.runLine, { colour: DIM });
    for (const p of run.sections.filter((s) => s.group === group)) part(p, true);
  };

  // An as-built's inventory is the run's, with what each row rests on.
  if (on('devices') && fromRun) {
    doc.newPage(SECTION_LABEL.devices);
    doc.heading('Device inventory');
    runParts('inventory');
  } else if (on('devices')) {
    doc.newPage(SECTION_LABEL.devices);
    doc.heading('Device inventory');
    doc.table(
      [{ title: 'Name', width: 0.19 }, { title: 'Type', width: 0.13 }, { title: 'Address', width: 0.13 }, { title: 'Model', width: 0.18 }, { title: 'Serial', width: 0.15 }, { title: 'Site / rack', width: 0.13 }, { title: 'Status', width: 0.09 }],
      r.devices.map((d) => [d.name, d.type, d.address, d.model, d.serial, d.location, d.status]),
      'The project has no devices.',
    );
  }

  if (on('ports')) {
    doc.newPage(SECTION_LABEL.ports);
    doc.heading('Port inventory');
    doc.table(
      [{ title: 'Device', width: 0.22 }, { title: 'Port', width: 0.14 }, { title: 'Status', width: 0.15 }, { title: 'Speed', width: 0.12 }, { title: 'VLAN', width: 0.17 }, { title: 'Errors', width: 0.2, align: 'right' }],
      r.ports.map((p) => [p.device, p.port, p.status, p.speed, p.vlan, p.errors]),
      'No crawl has read any ports yet. Run a crawl with "Ports and VLANs" ticked to fill this in.',
    );
  }

  if (on('cables')) {
    doc.newPage(SECTION_LABEL.cables);
    doc.heading('Cable schedule');
    doc.table(
      [{ title: 'Device A', width: 0.2 }, { title: 'Port A', width: 0.13 }, { title: 'Device B', width: 0.2 }, { title: 'Port B', width: 0.13 }, { title: 'Cable', width: 0.14 }, { title: 'Length', width: 0.08 }, { title: 'Page', width: 0.12 }],
      r.cables.map((c) => [c.deviceA, c.portA, c.deviceB, c.portB, c.cable || c.label, c.length, c.page]),
      'There are no links between devices.',
    );
  }

  if (on('probes')) {
    doc.newPage(SECTION_LABEL.probes);
    doc.heading('Check configuration');
    doc.table(
      [{ title: 'Object', width: 0.2 }, { title: 'Check', width: 0.18 }, { title: 'Kind', width: 0.1 }, { title: 'Target', width: 0.2 }, { title: 'Every', width: 0.1 }, { title: 'Thresholds', width: 0.14 }, { title: 'On', width: 0.08 }],
      r.probes.map((p) => [p.object, p.name, p.kind, p.target, p.every, p.thresholds, p.enabled]),
      'No checks are configured.',
    );
  }

  if (on('results')) {
    doc.newPage(SECTION_LABEL.results);
    doc.heading('Results');
    if (r.resultsNote) doc.text(r.resultsNote, { colour: DIM });
    doc.table(
      [{ title: 'Object', width: 0.2 }, { title: 'Check', width: 0.2 }, { title: 'Status', width: 0.12 }, { title: 'Last RTT', width: 0.11, align: 'right' }, { title: 'Available', width: 0.11, align: 'right' }, { title: 'Last result', width: 0.26 }],
      r.results.map((x) => [x.object, x.name, x.status, x.rtt, x.availability, x.last]),
      'No checks have run.',
    );
    doc.subheading(`State changes (${r.transitions.length})`);
    doc.table(
      [{ title: 'Time', width: 0.2 }, { title: 'Object', width: 0.22 }, { title: 'Change', width: 0.18 }, { title: 'Detail', width: 0.4 }],
      r.transitions.map((t) => [t.time, t.object, t.change, t.detail]),
      'No state changed during the session.',
    );
  }

  if (on('diffs')) {
    doc.newPage(SECTION_LABEL.diffs);
    doc.heading('Changes');
    if (!r.diffs.length) doc.text('There is nothing earlier to compare with: a report of changes needs two validation sessions or two crawls that ran to their end.', { colour: DIM });
    for (const d of r.diffs) {
      doc.subheading(d.title);
      if (d.note) doc.text(d.note, { colour: DIM });
      if (d.notCompared) continue;
      doc.table(
        [{ title: 'What', width: 0.26 }, { title: 'Change', width: 0.22 }, { title: 'Before', width: 0.22 }, { title: 'After', width: 0.22 }, { title: '', width: 0.08 }],
        d.rows.map((x) => [x.subject, x.change, x.before, x.after, x.tone === 'worse' ? 'worse' : x.tone === 'better' ? 'better' : '']),
        'Nothing changed.',
      );
    }
  }

  if (on('backupCompare')) {
    doc.newPage(SECTION_LABEL.backupCompare);
    doc.heading(SECTION_LABEL.backupCompare);
    const m = r.beforeAfter;
    if (!m) doc.text(t('beforeAfter.reportNone'), { colour: DIM });
    else if (nothingShared(m)) doc.text(beforeAfterSummary(m));
    else {
      doc.text(`${t('beforeAfter.before')}: ${runLine(m.before)}. ${t('beforeAfter.after')}: ${runLine(m.after)}.`, { colour: DIM });
      doc.table(
        [{ title: t('beforeAfter.tile.compared'), width: 0.16, align: 'right' }, { title: t('beforeAfter.tile.changed'), width: 0.16, align: 'right' }, { title: t('beforeAfter.tile.unchanged'), width: 0.16, align: 'right' }, { title: t('beforeAfter.tile.partly'), width: 0.2, align: 'right' }, { title: t('beforeAfter.tile.onlyBefore'), width: 0.16, align: 'right' }, { title: t('beforeAfter.tile.onlyAfter'), width: 0.16, align: 'right' }],
        [[m.devices, m.changed.length, m.unchanged.length, m.partly.length, m.onlyBefore.length, m.onlyAfter.length].map(String)],
        '',
      );
      doc.text(t('beforeAfter.secretsNote'), { colour: DIM });
      doc.table(
        [{ title: t('beforeAfter.col.device'), width: 0.34 }, { title: t('beforeAfter.col.capture'), width: 0.26 }, { title: t('beforeAfter.col.result'), width: 0.4 }],
        [...m.changed.flatMap((c) => c.captures), ...m.missing].map((d) => [d.device, kindLabel(d.kind), captureResult(d)]),
        t('beforeAfter.nothingChanged'),
      );
      if (m.unchanged.length) doc.text(t('beforeAfter.unchangedLine', { count: m.unchanged.length, names: m.unchanged.join(', ') }), { colour: DIM });
      if (m.changed.length) doc.text(t('beforeAfter.columns'), { colour: DIM });
      const tone = { same: INK, added: '#1a7f43', removed: '#c4302b' } as const;
      for (const { device, captures } of m.changed) {
        for (const d of captures) {
          doc.subheading(`${device} · ${kindLabel(d.kind)}: ${captureResult(d)}`);
          for (const p of d.parts.filter((x) => x.status !== 'same')) {
            if (d.kind === 'show-commands') doc.text(`${p.name}: ${partStatusText(p)}`, { weight: 600 });
            if (p.approximate) doc.text(t('backup.compareApproximate'), { colour: DIM });
            const { hunks, cut } = limitHunks(p.hunks, REPORT_DIFF_LINES);
            const w = String(hunks.reduce((n, h) => Math.max(n, h.oldStart + h.oldLines, h.newStart + h.newLines), 0)).length;
            for (const h of hunks) {
              if (h.skippedBefore > 0) doc.text(t('backup.diffUnchanged', { count: h.skippedBefore }), { colour: DIM, size: 7.5, gap: 1 });
              doc.text(`${hunkPath(h) || t('backup.diffTopLevel')}  ${hunkRange(h)}`, { colour: DIM, size: 7.5, gap: 1 });
              doc.code(hunkText(h, w).map((text, i) => ({ text, colour: tone[h.lines[i]!.kind] })));
            }
            if (cut) doc.text(t('beforeAfter.reportCut', { shown: REPORT_DIFF_LINES }), { colour: DIM });
            else if (p.truncated) doc.text(t('backup.compareMore'), { colour: DIM });
          }
        }
      }
    }
  }

  if (on('backupChecks')) {
    doc.newPage(SECTION_LABEL.backupChecks);
    doc.heading(SECTION_LABEL.backupChecks);
    const c = r.backupChecks;
    if (!c) doc.text(t('beforeAfter.reportNone'), { colour: DIM });
    else if (!c.rows.length) doc.text(t('beforeAfter.checksNone'), { colour: DIM });
    else {
      doc.text(t('beforeAfter.checksRun', { run: runLine(c.run) }), { colour: DIM });
      doc.text(t('beforeAfter.checksCounts', c.counts));
      doc.table(
        [{ title: t('beforeAfter.col.verdict'), width: 0.12 }, { title: t('beforeAfter.col.check'), width: 0.2 }, { title: t('beforeAfter.col.device'), width: 0.18 }, { title: t('beforeAfter.col.severity'), width: 0.1 }, { title: t('beforeAfter.col.evidence'), width: 0.4 }],
        c.rows.map((x) => [x.verdict, x.check, x.device, x.severity, x.evidence]),
        t('beforeAfter.checksNone'),
      );
    }
  }

  if (on('baselines')) {
    doc.newPage(SECTION_LABEL.baselines);
    doc.heading(SECTION_LABEL.baselines);
    const rows = r.baselines ?? [];
    if (!rows.length) doc.text(t('baselines.reportNone'), { colour: DIM });
    else {
      doc.text(t('baselines.reportNote'), { colour: DIM });
      doc.table(
        [{ title: t('baselines.colDevice'), width: 0.22 }, { title: t('baselines.colBaseline'), width: 0.22 }, { title: t('baselines.colFrom'), width: 0.12 }, { title: t('baselines.colTaken'), width: 0.18 }, { title: t('baselines.colResult'), width: 0.26 }],
        rows.map((x) => [x.device, x.baseline, x.source, x.taken, x.result]),
        t('baselines.reportNone'),
      );
      for (const x of rows.filter((x) => x.lines.length > 0)) {
        doc.subheading(`${x.device} · ${x.baseline}`);
        doc.text(x.lines.join('\n'), { size: 8 });
        if (x.more > 0) doc.text(t('baselines.reportMore', { count: x.more }), { colour: DIM });
      }
    }
  }

  if (on('addressing')) {
    doc.newPage(SECTION_LABEL.addressing);
    doc.heading(SECTION_LABEL.addressing);
    runParts('addressing');
  }

  if (on('configSummary')) {
    doc.newPage(SECTION_LABEL.configSummary);
    doc.heading(SECTION_LABEL.configSummary);
    runParts('configuration');
  }

  if (on('citations')) {
    doc.newPage(SECTION_LABEL.citations);
    doc.heading(SECTION_LABEL.citations);
    if (!run) doc.text(t('asbuilt.noRun'), { colour: DIM });
    else if (run.citationsWithheld) doc.text(run.citationsWithheld, { colour: DIM });
    else {
      doc.text(`${run.runLine} ${run.times}`, { colour: DIM });
      doc.table(
        [{ title: t('asbuilt.col.number'), width: 0.06, align: 'right' }, { title: t('asbuilt.col.device'), width: 0.15 }, { title: t('asbuilt.col.command'), width: 0.25 }, { title: t('asbuilt.col.line'), width: 0.07, align: 'right' }, { title: t('asbuilt.col.when'), width: 0.17 }, { title: t('asbuilt.col.handle'), width: 0.3 }],
        run.citations.map((c) => [String(c.n), c.device, c.command, c.line, c.when, c.handle]),
        t('asbuilt.noneInRun'),
      );
    }
  }

  if (on('appendix')) {
    doc.newPage(SECTION_LABEL.appendix);
    doc.heading('Appendix');
    doc.subheading('How to read this report');
    doc.text('Every result was produced by a check run from the machine where Corelens was running. A healthy result proves that machine could reach the target with the configured method at that moment. It does not prove that every drawn link on the way is healthy, nor that application traffic flows end to end. A link\'s state follows the health rule chosen for it.');
    doc.text('Availability is the share of the time a check was running in which it was not down, over the period stated with the results; where no history of a check is kept, it is the share of the samples held when the report was made that were healthy or warning.' +
      (fromRun ? '' : ' Inventory, ports and neighbours are what the last crawl read from each device; a device that has not been crawled shows what was drawn or imported.'));
    if (run) {
      doc.subheading(r.template.id === 'asbuilt' ? 'How the as-built was made' : 'The collection run');
      doc.text(`${t(numbered ? 'asbuilt.howToRead' : 'asbuilt.howToReadSources')} ${run.times}`);
    }
    if (r.modelSummary && on('summary')) {
      doc.subheading(t('modelSummary.heading'));
      doc.text(t('modelSummary.howToRead', { label: r.modelSummary.label }));
    }
    doc.subheading('Statuses');
    doc.text((Object.keys(STATUS_LABEL) as HealthStatus[]).map((k) => STATUS_LABEL[k]).join(' · '));
    doc.subheading('Made by');
    doc.text(`Corelens, ${when}. Template: ${r.template.name}. Sections: ${contents.join(', ')}.`);
  }

  return doc.finish(cover);
}
