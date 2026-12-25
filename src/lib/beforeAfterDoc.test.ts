import { describe, expect, it } from 'vitest';

import { backupChecksView, beforeAfterHtml, beforeAfterMarkdown, beforeAfterModel, beforeAfterSummary, nothingShared } from './beforeAfterDoc';
import type { BackupCheck, CheckResult } from './checks';
import type { ComparedDevice, ComparedPart, HunkLine } from './ipc';
import { REPORT_TEMPLATES, reportPages, type ReportInput } from './reportPdf';

// Every name, address and line here is invented for the test.

const part = (name: string, status: ComparedPart['status'], extra: Partial<ComparedPart> = {}): ComparedPart => ({
  name, status, added: 0, removed: 0, lines: [], hunks: [], truncated: false, approximate: false, ...extra,
});
const hl = (kind: HunkLine['kind'], value: string, old: number | null, nw: number | null): HunkLine => ({ kind, value, old, new: nw });

const COMPARISON: ComparedDevice[] = [
  {
    device: 'LAB-SW-A', kind: 'running', before: 'b.txt', after: 'a.txt', changed: 1,
    parts: [part('running', 'changed', {
      added: 1, removed: 1,
      hunks: [{ path: ['interface GigabitEthernet1/0/3'], oldStart: 11, oldLines: 3, newStart: 11, newLines: 3, skippedBefore: 10, lines: [
        hl('same', 'interface GigabitEthernet1/0/3', 11, 11),
        hl('removed', ' description old <uplink>', 12, null),
        hl('added', ' description new & <script>alert(1)</script>', null, 12),
        hl('same', ' no shutdown', 13, 13),
      ] }],
    })],
  },
  {
    device: 'LAB-SW-A', kind: 'show-commands', before: 'b.txt', after: 'a.txt', changed: 1,
    parts: [
      part('show clock', 'changed', { added: 1, removed: 1, hunks: [{ path: [], oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, skippedBefore: 0, lines: [hl('removed', '09:00:01', 1, null), hl('added', '11:00:01', null, 1)] }] }),
      part('show cdp neighbors', 'same'),
    ],
  },
  { device: 'LAB-RTR-B', kind: 'running', before: 'b.txt', after: 'a.txt', changed: 0, parts: [part('running', 'same')] },
  { device: 'LAB-FW-C', kind: 'running', before: 'b.txt', after: null, changed: 1, parts: [part('running', 'onlyBefore')] },
  { device: 'LAB-<b>evil</b>', kind: 'running', before: null, after: 'a.txt', changed: 1, parts: [part('running', 'onlyAfter')] },
];

const model = beforeAfterModel(COMPARISON, { before: '20260828-090000', after: '20260828-110000' }, { subtitle: 'Example Co · Lab · HQ', made: '2026-08-28 12:00:00 UTC' });

describe('the before-and-after document', () => {
  it('counts the devices compared, changed, unchanged and in one run only', () => {
    expect(model.devices).toBe(4);
    expect(model.changed.map((c) => c.device)).toEqual(['LAB-SW-A']);
    expect(model.changed[0]!.captures.map((c) => c.kind)).toEqual(['running', 'show-commands']);
    expect(model.unchanged).toEqual(['LAB-RTR-B']);
    expect(model.onlyBefore).toEqual(['LAB-FW-C']);
    expect(model.onlyAfter).toEqual(['LAB-<b>evil</b>']);
    expect(model.missing).toHaveLength(2);
  });

  it('writes Markdown with the runs, the counts, and each change numbered on both sides under its section', () => {
    const md = beforeAfterMarkdown(model);
    expect(md).toMatch(/^# Before and after\n/);
    expect(md).toContain('- Before: 2026-08-28 09:00:00 (run 20260828-090000)');
    expect(md).toContain('- After: 2026-08-28 11:00:00 (run 20260828-110000)');
    expect(md).toContain('| 4 | 1 | 1 | 0 | 1 | 1 |');
    expect(md).toContain('### LAB-SW-A');
    expect(md).toContain('#### running config: +1 −1');
    expect(md).toContain('interface GigabitEthernet1/0/3 `-11,3 +11,3`');
    expect(md).toContain('_10 unchanged lines_');
    expect(md).toContain('12    - ' + ' description old <uplink>');
    expect(md).toContain('   12 + ' + ' description new & <script>alert(1)</script>');
    expect(md).toContain('11 11   interface GigabitEthernet1/0/3');
    // A show command that changed is named; one that did not is left out.
    expect(md).toContain('**show clock**: +1 −1');
    expect(md).not.toContain('show cdp neighbors');
    expect(md).toContain('1 device is the same in both runs: LAB-RTR-B.');
    expect(md).toContain('| LAB-FW-C | running config | only in the before run |');
    // A device's own name is set so it reads as written, not as markup.
    expect(md).toContain('| LAB-\\<b\\>evil\\</b\\> | running config | only in the after run |');
  });

  it('fences a diff longer than any backticks the device wrote', () => {
    const ticks = beforeAfterModel([{ ...COMPARISON[0]!, parts: [part('running', 'changed', { added: 1, hunks: [{ path: [], oldStart: 0, oldLines: 0, newStart: 1, newLines: 1, skippedBefore: 0, lines: [hl('added', 'banner ````', null, 1)] }] })] }],
      { before: '20260828-090000', after: '20260828-110000' }, { subtitle: '', made: 'now' });
    expect(beforeAfterMarkdown(ticks)).toContain('`````\n  1 + banner ````\n`````');
  });

  it('writes one self-contained HTML page in the look of the other reports', () => {
    const html = beforeAfterHtml(model);
    expect(html.startsWith('<!doctype html>')).toBe(true);
    expect(html).toContain('--ink:#1b2430');
    expect(html).not.toMatch(/<script|<link|src=|https?:/);
    expect(html).toContain('<h1>Before and after</h1>');
    expect(html).toContain('data-part="tiles"');
    expect(html.match(/data-part="hunk"/g)).toHaveLength(2);
    expect(html).toContain('10 unchanged lines');
    expect(html).toContain('-11,3 +11,3');
  });

  it('escapes what a device wrote in HTML', () => {
    const html = beforeAfterHtml(model);
    expect(html).toContain(' description new &amp; &lt;script&gt;alert(1)&lt;/script&gt;');
    expect(html).toContain(' description old &lt;uplink&gt;');
    expect(html).toContain('<td>LAB-&lt;b&gt;evil&lt;/b&gt;</td>');
    expect(html).not.toContain('<b>evil</b>');
  });

  // A device in both runs whose one capture there is the same, with the
  // other kinds in the after run only, was in none of the counts: seven
  // devices compared added up to six.
  it('counts every device once, a device with a capture in one run only among them', () => {
    const partly = beforeAfterModel([
      { device: 'LAB-SW-D', kind: 'running', before: 'b.txt', after: 'a.txt', changed: 0, parts: [part('running', 'same')] },
      { device: 'LAB-SW-D', kind: 'startup', before: null, after: 'a.txt', changed: 1, parts: [part('startup', 'onlyAfter')] },
      { device: 'LAB-SW-E', kind: 'running', before: null, after: 'a.txt', changed: 1, parts: [part('running', 'onlyAfter')] },
    ], { before: '20260828-090000', after: '20260828-110000' }, { subtitle: '', made: 'now' });
    expect(partly.partly).toEqual(['LAB-SW-D']);
    const counted = partly.changed.length + partly.unchanged.length + partly.partly.length + partly.onlyBefore.length + partly.onlyAfter.length;
    expect(counted).toBe(partly.devices);
    expect(beforeAfterMarkdown(partly)).toContain('| 2 | 0 | 0 | 1 | 0 | 1 |');
    expect(beforeAfterHtml(partly)).toContain('<b>1</b><span>with a capture in one run only</span>');
    // The page says the same counts as the file.
    expect(beforeAfterSummary(partly)).toBe(
      '2 devices compared between 2026-08-28 09:00:00 and 2026-08-28 11:00:00: 0 changed, 0 unchanged, 1 with a capture in one run only, 0 only in the before run, 1 only in the after run.',
    );
  });

  it('says when nothing changed', () => {
    const same = beforeAfterModel([COMPARISON[2]!], { before: '20260828-090000', after: '20260828-110000' }, { subtitle: '', made: 'now' });
    expect(beforeAfterMarkdown(same)).toContain('Nothing changed on any device in both runs.');
    expect(beforeAfterHtml(same)).toContain('Nothing changed on any device in both runs.');
  });
});

const meta = { id: 'p', name: 'Lab', customer: 'Example Co', site: 'HQ', ticket: '', engineer: '', description: '', createdAt: 0, updatedAt: 0, archived: false };
const verification = REPORT_TEMPLATES.find((t) => t.id === 'verification')!;
const input = (over: Partial<ReportInput> = {}): ReportInput => ({
  meta, template: verification, sections: ['backupCompare', 'backupChecks'], generatedAt: new Date(0),
  statusCounts: { healthy: 0, warning: 0, down: 0, unknown: 0, disabled: 0, maintenance: 0 }, linkCount: 0,
  diagrams: [], devices: [], ports: [], cables: [], probes: [], results: [], transitions: [], diffs: [], ...over,
});
const text = (svg: string) => [...svg.matchAll(/<text[^>]*>([^<]*)<\/text>/g)].map((m) => m[1]);

describe('the post-change verification report', () => {
  it('has the before-and-after and the checks among its sections', () => {
    expect(verification.sections).toEqual(expect.arrayContaining(['backupCompare', 'backupChecks']));
  });

  it('says when no pair of backup runs was chosen', () => {
    const all = reportPages(input()).flatMap(text).join(' ');
    expect(all.match(/No before-and-after pair of backup runs was chosen/g)).toHaveLength(2);
  });

  it('prints the comparison: runs, counts, each capture, and the hunks with both line numbers and spaces kept', () => {
    const pages = reportPages(input({ beforeAfter: model }));
    const all = pages.flatMap(text);
    expect(all).toContain('Before and after (backups)');
    expect(all.join(' ')).toContain('Before: 2026-08-28 09:00:00 (run 20260828-090000). After: 2026-08-28 11:00:00 (run 20260828-110000).');
    expect(all).toContain('LAB-SW-A · running config: +1 −1');
    expect(all).toContain('interface GigabitEthernet1/0/3 -11,3 +11,3');
    expect(all).toContain('   12 +  description new &amp; &lt;script&gt;alert(1)&lt;/script&gt;');
    expect(all).toContain('only in the before run');
    expect(pages.join('')).toContain('xml:space="preserve"');
    expect(pages.join('')).not.toContain('<script>');
  });

  it('prints at most so many changed lines of one part, and says the rest are in the saved comparison', () => {
    const lines = Array.from({ length: 120 }, (_, i) => hl('added', `vlan ${i + 1}`, null, i + 1));
    const big = beforeAfterModel([{ device: 'LAB-SW-A', kind: 'running', before: 'b', after: 'a', changed: 1,
      parts: [part('running', 'changed', { added: 120, hunks: [{ path: [], oldStart: 0, oldLines: 0, newStart: 1, newLines: 120, skippedBefore: 0, lines }] })] }],
    { before: '20260828-090000', after: '20260828-110000' }, { subtitle: '', made: 'now' });
    const all = reportPages(input({ beforeAfter: big, sections: ['backupCompare'] })).flatMap(text);
    expect(all.filter((x) => /^ *\d+ \+ vlan /.test(x!))).toHaveLength(80);
    expect(all.join(' ')).toMatch(/Only the first 80 changed lines of this part are printed/);
  });

  it('prints the checks on the after run, failures first, with the line that decided each', () => {
    const checks: BackupCheck[] = [
      { id: 'c1', name: 'Default route', command: 'show ip route', expect: 'contains', pattern: '0.0.0.0/0', ignoreCase: false, block: '', severity: 'critical', roles: [] },
      { id: 'c2', name: '', command: 'show log', expect: 'notContains', pattern: 'flap', ignoreCase: true, block: '', severity: 'warning', roles: [] },
    ];
    const results: CheckResult[] = [
      { device: 'LAB-SW-A', checkId: 'c1', verdict: 'pass', severity: 'critical', block: null, line: 4, evidence: 'S* 0.0.0.0/0 [1/0] via 192.0.2.1', why: 'found' },
      { device: 'LAB-SW-A', checkId: 'c2', verdict: 'fail', severity: 'warning', block: null, line: 9, evidence: 'Gi0/1 flap <detected>', why: 'found where it must not be' },
    ];
    const view = backupChecksView('20260828-110000', checks, results);
    expect(view.counts).toEqual({ pass: 1, fail: 1, other: 0 });
    expect(view.rows[0]!.verdict).toBe('Fail');
    expect(view.rows[0]!.check).toBe('show log');
    const all = reportPages(input({ backupChecks: view, sections: ['backupChecks'] })).flatMap(text).join(' ');
    expect(all).toContain('Checks (backups)');
    expect(all).toContain('1 passed, 1 failed, 0 not answered.');
    expect(all).toContain('Default route');
    expect(all).toContain('line 9: Gi0/1 flap &lt;detected&gt;');
    expect(all.indexOf('Fail')).toBeLessThan(all.indexOf('Pass'));
    const none = reportPages(input({ backupChecks: backupChecksView('20260828-110000', [], []), sections: ['backupChecks'] })).flatMap(text).join(' ');
    expect(none).toContain('No checks are set up in the Backups tab.');
  });
});

describe('two runs of other devices', () => {
  const only = (device: string, before: string | null, after: string | null, kind: ComparedDevice['kind'] = 'running'): ComparedDevice =>
    ({ device, kind, before, after, changed: 1, parts: [part(kind, before ? 'onlyBefore' : 'onlyAfter')] });
  const of = (comparison: ComparedDevice[]) => beforeAfterModel(comparison, { before: '20260828-090000', after: '20260828-110000' }, { subtitle: '', made: '' });

  it('are said to have nothing in common, not six devices compared', () => {
    const none = of([only('ACC-2', 'b', null), only('ACC-3', 'b', null), only('CORE-1', null, 'a')]);
    expect(nothingShared(none)).toBe(true);
    expect(beforeAfterSummary(none)).toBe('Nothing was compared: no device has a capture of the same kind in both runs. The run of 2026-08-28 09:00:00 is of 2 devices, the run of 2026-08-28 11:00:00 of 1 device.');
    // The same device, and nothing of the same kind of it.
    expect(nothingShared(of([only('ACC-2', 'b', null), only('ACC-2', null, 'a', 'show-commands')]))).toBe(true);
    expect(nothingShared(model)).toBe(false);
    expect(nothingShared(of([]))).toBe(false);
  });

  it('are said to have compared nothing in the report too, with no counts and no list', () => {
    const none = of([only('ACC-2', 'b', null), only('CORE-1', null, 'a')]);
    const all = reportPages(input({ beforeAfter: none, sections: ['backupCompare'] })).flatMap(text).join(' ');
    expect(all).toContain('Nothing was compared: no device has');
    expect(all).not.toContain('CORE-1');
    expect(all).not.toContain('Unchanged');
  });
});
