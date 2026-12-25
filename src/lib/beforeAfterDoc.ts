/**
 * Two backup runs compared, as a document to pass on: Markdown, or one
 * self-contained HTML page in the look of the app's other HTML reports.
 *
 * It holds which runs were compared and when, how many devices, which
 * changed and how (each command or configuration that differs, in the
 * sectioned hunks the Backups tab draws: numbered on both sides, with the
 * unchanged lines around each change and the stretches between counted),
 * and the devices that were the same or were in one run only.
 *
 * The comparison it is made from is asked for masked: every line has been
 * through the scrub every export goes through. Device text is still
 * escaped here, in HTML and in Markdown, because a device names itself.
 */
import { t } from '../i18n';
import { hunkPath, hunkRange } from './configDiff';
import { describeStamp } from './fileNames';
import { checkLabel, orderResults, summarise, type BackupCheck, type CheckResult } from './checks';
import type { CaptureKindSlug, ComparedDevice, ComparedPart, DiffHunk } from './ipc';
import { esc, reportHead } from './reportPage';
import type { TimeFormat } from './timeFormat';

export interface BeforeAfterModel {
  title: string;
  /** Customer, project and site, as other exports head themselves. */
  subtitle: string;
  before: string;
  after: string;
  made: string;
  /** Every device in either run. */
  devices: number;
  /** Captures in both runs that differ, by device in the order compared. */
  changed: { device: string; captures: ComparedDevice[] }[];
  /** Devices whose every capture is the same in both runs. */
  unchanged: string[];
  /** Devices in both runs, the same in what both have, with a capture of
   *  some kind in one run only. Each device is counted once, in one of
   *  changed, unchanged, partly, onlyBefore and onlyAfter. */
  partly: string[];
  /** A device's capture of a kind that is in one run only. */
  missing: ComparedDevice[];
  /** Captures in both runs: with none, nothing was compared. */
  shared: number;
  /** Devices in one run only, wholly. */
  onlyBefore: string[];
  onlyAfter: string[];
}

export function kindLabel(kind: CaptureKindSlug): string {
  return t(`beforeAfter.kind.${kind}`);
}

export function partStatusText(p: ComparedPart): string {
  return p.status === 'changed'
    ? t('beforeAfter.status.changed', { added: p.added, removed: p.removed })
    : t(`beforeAfter.status.${p.status}`);
}

/** What a capture's comparison comes to, in a few words. */
export function captureResult(d: ComparedDevice): string {
  if (d.before === null) return t('beforeAfter.status.onlyAfter');
  if (d.after === null) return t('beforeAfter.status.onlyBefore');
  if (d.changed === 0) return t('beforeAfter.status.same');
  if (d.parts.length === 1) return partStatusText(d.parts[0]!);
  return t('beforeAfter.commandsDiffer', { changed: d.changed, count: d.parts.length });
}

const inOneRun = (d: ComparedDevice) => d.before === null || d.after === null;

export function beforeAfterModel(
  comparison: readonly ComparedDevice[],
  runs: { before: string; after: string },
  context: { subtitle: string; made: string },
): BeforeAfterModel {
  const byDevice = new Map<string, ComparedDevice[]>();
  for (const d of comparison) byDevice.set(d.device, [...(byDevice.get(d.device) ?? []), d]);
  const changed: BeforeAfterModel['changed'] = [];
  const unchanged: string[] = [];
  const partly: string[] = [];
  const onlyBefore: string[] = [];
  const onlyAfter: string[] = [];
  for (const [device, captures] of byDevice) {
    if (captures.every((c) => c.after === null)) onlyBefore.push(device);
    else if (captures.every((c) => c.before === null)) onlyAfter.push(device);
    else {
      const differ = captures.filter((c) => !inOneRun(c) && c.changed > 0);
      if (differ.length > 0) changed.push({ device, captures: differ });
      else if (captures.every((c) => !inOneRun(c))) unchanged.push(device);
      else partly.push(device);
    }
  }
  return {
    title: t('beforeAfter.title'),
    subtitle: context.subtitle,
    before: runs.before,
    after: runs.after,
    made: context.made,
    devices: byDevice.size,
    changed,
    unchanged,
    partly,
    missing: comparison.filter(inOneRun),
    shared: comparison.filter((d) => !inOneRun(d)).length,
    onlyBefore,
    onlyAfter,
  };
}

/** A device's own words, set in Markdown so they read as written. */
function md(s: string): string {
  return s.replace(/[\\`*_[\]<>|#~]/g, (c) => `\\${c}`).replace(/\r?\n/g, ' ');
}

/** A code fence longer than any run of backticks in what it holds. */
function fence(body: string): string {
  const longest = Math.max(0, ...(body.match(/`+/g) ?? []).map((r) => r.length));
  return '`'.repeat(Math.max(3, longest + 1));
}

const MARK = { same: ' ', added: '+', removed: '-' } as const;

function width(hunks: readonly DiffHunk[]): number {
  return String(hunks.reduce((m, h) => Math.max(m, h.oldStart + h.oldLines, h.newStart + h.newLines), 0)).length;
}

/** A hunk's lines as text: old number, new number, mark, the line. */
export function hunkText(h: DiffHunk, w: number): string[] {
  const no = (n: number | null) => (n === null ? '' : String(n)).padStart(w, ' ');
  return h.lines.map((l) => `${no(l.old)} ${no(l.new)} ${MARK[l.kind]} ${l.value}`);
}

/** Whether two runs have nothing in common to compare: no device with a
 *  capture of the same kind in both. */
export const nothingShared = (m: BeforeAfterModel) => m.devices > 0 && m.shared === 0;

/** The counts in one sentence, as the Backups tab says them over the
 *  comparison: the same model the saved document is made from. */
export function beforeAfterSummary(m: BeforeAfterModel, format?: TimeFormat): string {
  if (nothingShared(m)) {
    return t('beforeAfter.nothingShared', {
      before: describeStamp(m.before, format),
      after: describeStamp(m.after, format),
      onlyBefore: t('plural.device', { count: m.onlyBefore.length + m.partly.length }),
      onlyAfter: t('plural.device', { count: m.onlyAfter.length + m.partly.length }),
    });
  }
  return t('beforeAfter.summaryLine', {
    count: m.devices,
    before: describeStamp(m.before, format),
    after: describeStamp(m.after, format),
    changed: m.changed.length,
    unchanged: m.unchanged.length,
    partly: m.partly.length,
    onlyBefore: m.onlyBefore.length,
    onlyAfter: m.onlyAfter.length,
  });
}

export const runLine = (stamp: string) => `${describeStamp(stamp)} (${t('beforeAfter.run', { stamp })})`;

export function beforeAfterMarkdown(m: BeforeAfterModel): string {
  const out: string[] = [`# ${md(m.title)}`, ''];
  if (m.subtitle) out.push(md(m.subtitle), '');
  out.push(
    `- ${t('beforeAfter.before')}: ${runLine(m.before)}`,
    `- ${t('beforeAfter.after')}: ${runLine(m.after)}`,
    `- ${t('beforeAfter.made', { when: m.made })}`,
    '',
    `## ${t('beforeAfter.summaryHead')}`,
    '',
    `| ${t('beforeAfter.tile.compared')} | ${t('beforeAfter.tile.changed')} | ${t('beforeAfter.tile.unchanged')} | ${t('beforeAfter.tile.partly')} | ${t('beforeAfter.tile.onlyBefore')} | ${t('beforeAfter.tile.onlyAfter')} |`,
    '| ---: | ---: | ---: | ---: | ---: | ---: |',
    `| ${m.devices} | ${m.changed.length} | ${m.unchanged.length} | ${m.partly.length} | ${m.onlyBefore.length} | ${m.onlyAfter.length} |`,
    '',
    t('beforeAfter.secretsNote'),
    '',
    `## ${t('beforeAfter.changedHead')}`,
    '',
  );
  if (m.changed.length === 0) out.push(t('beforeAfter.nothingChanged'), '');
  else out.push(t('beforeAfter.columns'), '');
  for (const { device, captures } of m.changed) {
    out.push(`### ${md(device)}`, '');
    for (const d of captures) {
      out.push(`#### ${kindLabel(d.kind)}: ${captureResult(d)}`, '');
      for (const p of d.parts.filter((x) => x.status !== 'same')) {
        if (d.kind === 'show-commands') out.push(`**${md(p.name)}**: ${partStatusText(p)}`, '');
        if (p.approximate) out.push(`_${t('backup.compareApproximate')}_`, '');
        const w = width(p.hunks);
        for (const h of p.hunks) {
          if (h.skippedBefore > 0) out.push(`_${t('backup.diffUnchanged', { count: h.skippedBefore })}_`, '');
          out.push(`${md(hunkPath(h) || t('backup.diffTopLevel'))} \`${hunkRange(h)}\``, '');
          const body = hunkText(h, w).join('\n');
          const f = fence(body);
          out.push(f, body, f, '');
        }
        if (p.truncated) out.push(`_${t('backup.compareMore')}_`, '');
      }
    }
  }
  if (m.unchanged.length > 0) {
    out.push(`## ${t('beforeAfter.unchangedHead')}`, '', t('beforeAfter.unchangedLine', { count: m.unchanged.length, names: m.unchanged.map(md).join(', ') }), '');
  }
  if (m.missing.length > 0) {
    out.push(`## ${t('beforeAfter.missingHead')}`, '', t('beforeAfter.missingNote'), '',
      `| ${t('beforeAfter.col.device')} | ${t('beforeAfter.col.capture')} | ${t('beforeAfter.col.result')} |`, '| --- | --- | --- |');
    for (const d of m.missing) out.push(`| ${md(d.device)} | ${kindLabel(d.kind)} | ${captureResult(d)} |`);
    out.push('');
  }
  return out.join('\n');
}

const DIFF_STYLE = `.diff{border:1px solid var(--line);border-radius:6px;margin:4px 0 12px;break-inside:avoid}
.diff .hh{background:var(--band);padding:4px 8px;font-family:"SF Mono",Consolas,"Liberation Mono",monospace;font-size:12px}.diff .hh span{color:var(--dim);margin-left:8px}
.diff pre{margin:0;padding:4px 0;font:12px/1.45 "SF Mono",Consolas,"Liberation Mono",monospace;white-space:pre-wrap;overflow-wrap:anywhere}
.diff pre span{display:block;padding:0 8px}.diff .added{background:#e6f4ea}.diff .removed{background:#fbe9e7}
.diff .no{display:inline-block;color:var(--dim);text-align:right;margin-right:8px;user-select:none}
.gap{color:var(--dim);font-size:12px;font-style:italic;margin:2px 0}.part{margin:8px 0 4px}`;

export function beforeAfterHtml(m: BeforeAfterModel): string {
  const out: string[] = [reportHead(m.title, DIFF_STYLE)];
  out.push(`<h1>${esc(m.title)}</h1><p class="sub">${m.subtitle ? `${esc(m.subtitle)}<br>` : ''}${esc(t('beforeAfter.before'))}: ${esc(runLine(m.before))}<br>${esc(t('beforeAfter.after'))}: ${esc(runLine(m.after))}</p>`);
  out.push(`<div class="tiles" data-part="tiles">
<div class="tile"><b>${m.devices}</b><span>${esc(t('beforeAfter.tile.compared'))}</span></div>
<div class="tile"><b class="st down">${m.changed.length}</b><span>${esc(t('beforeAfter.tile.changed'))}</span></div>
<div class="tile"><b class="st up">${m.unchanged.length}</b><span>${esc(t('beforeAfter.tile.unchanged'))}</span></div>
<div class="tile"><b>${m.partly.length}</b><span>${esc(t('beforeAfter.tile.partly'))}</span></div>
<div class="tile"><b>${m.onlyBefore.length}</b><span>${esc(t('beforeAfter.tile.onlyBefore'))}</span></div>
<div class="tile"><b>${m.onlyAfter.length}</b><span>${esc(t('beforeAfter.tile.onlyAfter'))}</span></div></div>`);
  out.push(`<p class="note">${esc(t('beforeAfter.secretsNote'))}</p>`);
  out.push(`<h2>${esc(t('beforeAfter.changedHead'))}</h2>`);
  out.push(`<p class="note">${esc(t(m.changed.length === 0 ? 'beforeAfter.nothingChanged' : 'beforeAfter.columns'))}</p>`);
  for (const { device, captures } of m.changed) {
    out.push(`<section data-device="${esc(device)}"><h3>${esc(device)}</h3>`);
    for (const d of captures) {
      out.push(`<p class="part"><b>${esc(kindLabel(d.kind))}</b>: ${esc(captureResult(d))}</p>`);
      for (const p of d.parts.filter((x) => x.status !== 'same')) {
        if (d.kind === 'show-commands') out.push(`<p class="part"><span class="mono">${esc(p.name)}</span> <span class="note">${esc(partStatusText(p))}</span></p>`);
        if (p.approximate) out.push(`<p class="note">${esc(t('backup.compareApproximate'))}</p>`);
        const w = width(p.hunks);
        const no = (n: number | null) => `<span class="no" style="min-width:${w}ch">${n ?? ''}</span>`;
        for (const h of p.hunks) {
          if (h.skippedBefore > 0) out.push(`<p class="gap" data-part="gap">${esc(t('backup.diffUnchanged', { count: h.skippedBefore }))}</p>`);
          const lines = h.lines.map((l) => `<span class="${l.kind}">${no(l.old)}${no(l.new)}${MARK[l.kind]} ${esc(l.value)}</span>`).join('');
          out.push(`<div class="diff" data-part="hunk"><div class="hh">${esc(hunkPath(h) || t('backup.diffTopLevel'))}<span>${esc(hunkRange(h))}</span></div><pre>${lines}</pre></div>`);
        }
        if (p.truncated) out.push(`<p class="note">${esc(t('backup.compareMore'))}</p>`);
      }
    }
    out.push('</section>');
  }
  if (m.unchanged.length > 0) {
    out.push(`<h2>${esc(t('beforeAfter.unchangedHead'))}</h2><p data-part="unchanged">${esc(t('beforeAfter.unchangedLine', { count: m.unchanged.length, names: m.unchanged.join(', ') }))}</p>`);
  }
  if (m.missing.length > 0) {
    out.push(`<h2>${esc(t('beforeAfter.missingHead'))}</h2><p class="note">${esc(t('beforeAfter.missingNote'))}</p><table data-part="missing"><tr><th>${esc(t('beforeAfter.col.device'))}</th><th>${esc(t('beforeAfter.col.capture'))}</th><th>${esc(t('beforeAfter.col.result'))}</th></tr>`);
    for (const d of m.missing) out.push(`<tr><td>${esc(d.device)}</td><td>${esc(kindLabel(d.kind))}</td><td>${esc(captureResult(d))}</td></tr>`);
    out.push('</table>');
  }
  out.push(`<p class="note" style="margin-top:32px">${esc(t('beforeAfter.made', { when: m.made }))}</p></main></body></html>`);
  return out.join('');
}

/** The pass/fail checks of the Backups tab on one run, as a report prints
 *  them: the failures first. `rows` is empty where no check is set up. */
export interface BackupChecksView {
  run: string;
  counts: { pass: number; fail: number; other: number };
  rows: { verdict: string; check: string; device: string; severity: string; evidence: string }[];
}

export function backupChecksView(run: string, checks: readonly BackupCheck[], results: readonly CheckResult[]): BackupChecksView {
  const byId = new Map(checks.map((c) => [c.id, c]));
  const n = summarise([...results]);
  return {
    run,
    counts: { pass: n.pass, fail: n.fail, other: n.notCaptured + n.rejected + n.notApplicable },
    rows: orderResults([...results], [...checks]).map((r) => {
      const c = byId.get(r.checkId);
      const quoted = r.evidence !== null ? `${r.line !== null ? `line ${r.line}: ` : ''}${r.evidence}` : '';
      return {
        verdict: t(`beforeAfter.verdict.${r.verdict}`),
        check: c ? checkLabel(c) : r.checkId,
        device: r.device,
        severity: r.severity,
        evidence: [r.why, quoted].filter(Boolean).join(' '),
      };
    }),
  };
}
