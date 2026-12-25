import { describe, expect, it } from 'vitest';

import { REPORT_TEMPLATES, citedSentence, reportPages, wrap, type ReportInput } from './reportPdf';
import { asBuiltView, modelSummaryView } from './reportData';
import { ACL_A, VERSION_A, sampleAsBuilt } from './asBuilt.fixture';
import type { AsBuiltSummary } from './ipc';

const meta = { id: 'p', name: 'Lab <network>', customer: 'Example Co', site: 'HQ', ticket: 'CHG-1', engineer: 'Sam', description: '', createdAt: 0, updatedAt: 0, archived: false };

const input = (over: Partial<ReportInput> = {}): ReportInput => ({
  meta,
  template: REPORT_TEMPLATES[0]!,
  sections: REPORT_TEMPLATES[0]!.sections,
  generatedAt: new Date(0),
  statusCounts: { healthy: 3, warning: 1, down: 1, unknown: 0, disabled: 0, maintenance: 0 },
  linkCount: 2,
  diagrams: [{ name: 'Core', svg: '<?xml version="1.0"?>\n<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="600" viewBox="0 0 1200 600"><text>CORE-SW1</text></svg>' }],
  devices: Array.from({ length: 120 }, (_, i) => ({ name: `SW-${i}`, type: 'Access switch', address: `192.0.2.${i}`, model: 'C9200L', serial: `S${i}`, location: 'Lab / R01', status: 'Healthy' })),
  ports: [],
  cables: [{ page: 'Core', deviceA: 'SW-1', portA: 'Gi0/1', deviceB: 'SW-2', portB: 'Gi0/2', cable: 'C-1', length: '2 m', label: '' }],
  probes: [{ object: 'SW-1', name: 'Ping', kind: 'ICMP', target: '192.0.2.1', every: '5 s', thresholds: '3 / 2', enabled: 'yes' }],
  results: [
    { object: 'SW-1', name: 'Ping', status: 'Down', rtt: '—', availability: '80%', last: 'No reply' },
    { object: 'SW-2', name: 'Ping', status: 'Healthy', rtt: '2 ms', availability: '100%', last: 'Reply' },
  ],
  transitions: [],
  diffs: [],
  ...over,
});

const text = (svg: string) => [...svg.matchAll(/<text[^>]*>([^<]*)<\/text>/g)].map((m) => m[1]);

describe('the PDF report', () => {
  const pages = reportPages(input());

  it('starts with a title page naming the template, the project and its purpose', () => {
    const cover = text(pages[0]!);
    expect(cover).toContain('PRE-CHANGE BASELINE');
    expect(cover).toContain('Lab &lt;network&gt;');
    expect(cover.join(' ')).toMatch(/before the change/);
    expect(cover).toContain('CONTENTS');
  });

  it('numbers every page after the cover', () => {
    const n = pages.length;
    expect(text(pages[1]!)).toContain(`Page 2 of ${n}`);
    expect(text(pages[n - 1]!)).toContain(`Page ${n} of ${n}`);
  });

  it('lists what needs attention in the summary', () => {
    const summary = pages.slice(1).find((p) => text(p).includes('Summary'))!;
    expect(text(summary)).toContain('Needs attention');
    expect(text(summary)).toContain('No reply');
  });

  it('gives a drawing its own page, scaled into it with its own coordinates kept', () => {
    const page = pages.find((p) => text(p).includes('Diagram — Core'))!;
    const inner = /<svg xmlns="http:\/\/www.w3.org\/2000\/svg" x="([\d.]+)" y="([\d.]+)" width="([\d.]+)" height="([\d.]+)" viewBox="0 0 1200 600">/.exec(page);
    expect(inner, page.slice(0, 900)).not.toBeNull();
    expect(Number(inner![3])).toBeLessThanOrEqual(511 + 0.1);
    expect(page).not.toContain('<?xml version="1.0"?>');
  });

  it('breaks a long table across pages with its header repeated', () => {
    const inventory = pages.filter((p) => text(p).includes('C9200L'));
    expect(inventory.length).toBeGreaterThan(2);
    for (const p of inventory) expect(text(p)).toContain('Serial');
    expect(inventory.flatMap(text).filter((t) => /^SW-\d+$/.test(t!))).toHaveLength(120);
  });

  it('says what a missing section needs rather than leaving it blank', () => {
    const ports = pages.slice(1).find((p) => text(p).includes('Port inventory'))!;
    expect(text(ports).join(' ')).toMatch(/No crawl has read any ports yet/);
  });

  it('includes only the sections chosen, and a changes section says when there is nothing to compare', () => {
    const verification = REPORT_TEMPLATES.find((t) => t.id === 'verification')!;
    const v = reportPages(input({ template: verification, sections: verification.sections }));
    const all = v.flatMap(text);
    expect(v.slice(1).flatMap(text)).not.toContain('Device inventory');
    expect(all.join(' ')).toMatch(/nothing earlier to compare with/);
    const withDiff = reportPages(input({ template: verification, sections: ['diffs'], diffs: [{ title: 'Validation sessions', rows: [{ subject: 'SW-1 Ping', change: 'Availability fell', before: '100%', after: '80%', tone: 'worse' }] }] }));
    expect(withDiff).toHaveLength(2);
    expect(withDiff.flatMap(text)).toContain('Availability fell');
  });

  it('prints each device against its golden configuration, with the lines that differ, and says so when there is none', () => {
    const verification = REPORT_TEMPLATES.find((t) => t.id === 'verification')!;
    expect(verification.sections).toContain('baselines');
    const none = reportPages(input({ template: verification, sections: ['baselines'] }));
    expect(none.flatMap(text).join(' ')).toMatch(/No golden configuration is kept/);
    const rows = [
      { device: 'EXAMPLE-SW-B', baseline: 'Access', source: 'Backup', taken: '2026-08-29 09:00', result: '1 missing, 1 extra', lines: ['- ntp server 192.0.2.123', '+ interface Vlan10 › shutdown'], more: 3 },
      { device: 'EXAMPLE-SW-A', baseline: 'Access', source: 'Collection', taken: '2026-08-29 09:05', result: 'Matches', lines: [], more: 0 },
    ];
    const some = reportPages(input({ template: verification, sections: ['baselines'], baselines: rows })).flatMap(text);
    expect(some).toContain('Golden configurations');
    expect(some).toContain('1 missing, 1 extra');
    expect(some).toContain('Matches');
    expect(some).toContain('EXAMPLE-SW-B · Access');
    expect(some).toContain('- ntp server 192.0.2.123');
    expect(some.join(' ')).toMatch(/3 more lines are not printed/);
    expect(some.join(' ')).toMatch(/Secrets were removed/);
  });

  it('has the templates engineers are asked for', () => {
    expect(REPORT_TEMPLATES.map((t) => t.name)).toEqual(['Pre-change baseline', 'Post-change verification', 'Monthly health', 'New-site handover', 'As-built']);
  });

  it('wraps words to the width', () => {
    const lines = wrap('one two three four five six seven eight nine ten', 60, 10);
    expect(lines.length).toBeGreaterThan(2);
    expect(lines.join(' ')).toBe('one two three four five six seven eight nine ten');
  });
  // A cell was cut to what fits on one line of its column and ended in an
  // ellipsis: an address of fifteen characters, the app's own longer type
  // names and any long port name were printed incomplete, and the whole
  // value was nowhere in the report.
  it('prints what a table cell holds in full, on as many lines as it takes', () => {
    const pages = reportPages(input({
      devices: [{ name: 'DIST-SW1', type: 'Distribution switch', address: '192.168.100.200', model: 'C9300', serial: 'S1', location: 'Lab / R01', status: 'Healthy' }],
      cables: [{ page: 'Core', deviceA: 'A', portA: 'TenGigabitEthernet1/0/1', deviceB: 'B', portB: 'TenGigabitEthernet1/0/2', cable: '', length: '', label: '' }],
    }));
    const pieces = pages.flatMap(text);
    // A word too long for its column goes on to the next line: closed up, it is whole.
    const closedUp = pieces.join('');
    for (const whole of ['192.168.100.200', 'TenGigabitEthernet1/0/1', 'TenGigabitEthernet1/0/2']) {
      expect(closedUp, whole).toContain(whole);
    }
    expect(pieces.join(' ')).toMatch(/Distribution\s+switch/);
    expect(pieces.some((x) => (x ?? '').endsWith('…'))).toBe(false);
  });

});

describe('the as-built report', () => {
  const asbuilt = REPORT_TEMPLATES.find((t) => t.id === 'asbuilt')!;
  const made = (over: Partial<ReportInput> = {}) =>
    reportPages(input({
      template: asbuilt,
      sections: asbuilt.sections,
      asBuilt: asBuiltView(sampleAsBuilt()),
      diagrams: [{ name: 'Collection run of 2026-11-30 09:00:00 UTC', svg: '<svg xmlns="http://www.w3.org/2000/svg" width="800" height="600" viewBox="0 0 800 600"><text>EDGE-SW1</text></svg>', stamp: 'As collected at 2026-11-30 09:04:30 UTC' }],
      ...over,
    }));
  const pages = made();
  const flat = (svgs: string[]) => svgs.flatMap(text).join(' ');
  const pageOf = (heading: string) => pages.slice(1).filter((p) => text(p).includes(heading) && /font-size="15"/.test(p) && p.includes(`>${heading}</text>`));

  it('is the template for addressing, a configuration summary and citations', () => {
    expect(asbuilt.sections).toEqual(['summary', 'diagrams', 'devices', 'addressing', 'configSummary', 'citations', 'appendix']);
    const cover = text(pages[0]!);
    expect(cover).toContain('AS-BUILT');
    expect(cover).toContain('Collection run');
    expect(cover).toContain('2026-11-30 09:00:00 UTC');
    expect(cover).not.toContain('col-7');
    for (const s of ['Addressing', 'Configuration summary', 'Citations']) expect(cover).toContain(s);
  });

  it("stamps the run's diagram with when it was collected", () => {
    const page = pages.find((p) => text(p).includes('Diagram — Collection run of 2026-11-30 09:00:00 UTC'))!;
    expect(text(page)).toContain('As collected at 2026-11-30 09:04:30 UTC');
  });

  it("lists the run's inventory, not the drawing's, each row with its citation", () => {
    const inventory = flat(pageOf('Device inventory'));
    expect(inventory).toContain('FAKE0000001');
    expect(inventory).not.toMatch(/\bSW-\d+\b/);
    expect(inventory).toContain('Cited');
    expect(inventory).toMatch(/None found in this run\./);
    expect(inventory).toMatch(/None found by show switch at 2026-11-30 09:00:04 UTC/);
  });

  it('prints addressing per device, a withheld part as a line, and a not-collected table as such', () => {
    const addressing = flat(pageOf('Addressing'));
    expect(addressing).toContain('Addresses: EDGE-SW1');
    expect(addressing).toContain('192.0.2.1/24');
    expect(addressing).toContain('withheld: Addresses: EDGE-SW2 held something that looks like a secret');
    expect(addressing).toMatch(/VRFs .*Not collected in this run\./);
  });

  it('summarises configuration per device with every citation it rests on and why a table is missing', () => {
    const config = flat(pageOf('Configuration summary'));
    expect(config).toContain('Configuration: EDGE-SW1');
    expect(config).toContain('3 rules in 1 list');
    expect(config).toContain('1, 3');
    expect(config).toContain('show ip route failed (timeout): no prompt after 30 s');
  });

  it('gives every citation its device, command, log line, time and handle', () => {
    const cited = pageOf('Citations');
    const words = flat(cited);
    expect(words).toContain('show access-lists');
    expect(words).toContain('2026-11-30 09:00:03 UTC');
    expect(cited.flatMap(text).join('')).toContain(ACL_A.handle);
    expect(words).toMatch(/Corelens.s clock when the device.s reply arrived/);
  });

  it('says in the summary and the appendix which run it is and how it was made', () => {
    const all = flat(pages);
    expect(all).toContain('Collection run of 2026-11-30 09:00:00 UTC, collected live from 192.0.2.10');
    expect(all).toMatch(/2 devices \(2 reached\)/);
    expect(all).toMatch(/No device was asked and no model wrote any of it/);
  });

  it('says so where no run was chosen, rather than printing empty sections', () => {
    const none = flat(made({ asBuilt: undefined, sections: ['addressing', 'configSummary', 'citations'] }));
    expect(none.match(/No collection run was chosen/g)).toHaveLength(3);
  });

  it('prints each row\'s sources in full where the Citations section is not in the report', () => {
    const withoutCitations = made({ sections: asbuilt.sections.filter((s) => s !== 'citations') });
    const addressing = withoutCitations.slice(1).filter((p) => p.includes('>Addressing</text>')).flatMap(text).join(' ');
    expect(addressing).toContain('Source');
    expect(addressing).not.toContain('Cited');
    expect(addressing).toMatch(/show ip interface brief on EDGE-SW1, log line 2, 2026-11-30 09:00:02 UTC/);
    const words = flat(withoutCitations);
    expect(words).not.toMatch(/the Citations section gives/);
    expect(words).toMatch(/Each row ends with its sources/);
  });

  it('does the same in another template where an as-built section is ticked without Citations', () => {
    const handover = REPORT_TEMPLATES.find((t) => t.id === 'handover')!;
    const pdf = made({ template: handover, sections: [...handover.sections.filter((s) => s !== 'appendix'), 'addressing', 'appendix'] });
    const addressing = pdf.slice(1).filter((p) => p.includes('>Addressing</text>')).flatMap(text).join(' ');
    expect(addressing).toMatch(/show ip interface brief on EDGE-SW1, log line 2/);
    expect(flat(pdf)).not.toMatch(/the Citations section gives/);
  });

  it('prints each row\'s sources in full where the Citations part was withheld', () => {
    const a = sampleAsBuilt();
    const cites = a.parts.find((p) => p.group === 'citations')!;
    cites.rows = [];
    cites.withheld = true;
    const pdf = made({ asBuilt: asBuiltView(a) });
    const config = pdf.slice(1).filter((p) => p.includes('>Configuration summary</text>')).flatMap(text).join(' ');
    expect(config).toMatch(/show access-lists on dev-a, log line 3, 2026-11-30 09:00:03 UTC/);
    expect(flat(pdf)).not.toMatch(/the Citations section gives/);
  });

  it("counts the run's devices in the summary, not the drawing's", () => {
    const summary = pages.slice(1).filter((p) => p.includes('>Summary</text>')).flatMap(text).join(' ');
    expect(summary).not.toMatch(/120 devices/);
    expect(summary).toMatch(/2 devices \(2 reached\)/);
    expect(flat(pages)).not.toMatch(/a device that has not been crawled shows what was drawn/);
  });

  const summary: AsBuiltSummary = {
    runId: 'col-7',
    model: 'Ollama qwen3',
    sentences: [{ text: `EDGE-SW1 holds 3 rules in 1 list [${ACL_A.handle}, ${VERSION_A.handle}].`, handles: [ACL_A.handle, VERSION_A.handle] }],
    dropped: 1,
    withheldFacts: 0,
    leftOutFacts: 0,
  };
  const summaryPage = (svgs: string[]) => svgs.slice(1).filter((p) => p.includes('>Summary</text>')).flatMap(text).join(' ');

  it("refuses to make a report carrying a model's summary the engineer has not ticked as read", () => {
    expect(() => made({ modelSummary: modelSummaryView(summary, false) })).toThrow(/Tick that you have read it, or leave it out/);
  });

  it('prints a summary the engineer read under its label, each sentence ending with the citations it rests on', () => {
    const pdf = made({ modelSummary: modelSummaryView(summary, true) });
    const page = summaryPage(pdf);
    expect(page).toContain('Summary written by a model');
    expect(page).toContain('Written by Ollama qwen3; every sentence cites evidence; read before sending.');
    expect(page).toContain('EDGE-SW1 holds 3 rules in 1 list [3, 1].');
    expect(page).not.toContain('ev:');
    const all = flat(pdf);
    expect(all).toMatch(/Nothing else in this report was written by a model/);
    expect(flat(pages)).not.toMatch(/Written by|written by a model/i);
  });

  it("cites a summary's sentences by their handles where the report lists no citations", () => {
    const pdf = made({ sections: asbuilt.sections.filter((s) => s !== 'citations'), modelSummary: modelSummaryView(summary, true) });
    expect(summaryPage(pdf).replace(/ /g, '')).toContain(`[${ACL_A.handle},${VERSION_A.handle}]`.replace(/ /g, ''));
  });

  it('puts the marks before the full stop and takes the bracketed handles out', () => {
    expect(citedSentence(`A [${ACL_A.handle}]. `, '3')).toBe('A [3].');
    expect(citedSentence(`B [${ACL_A.handle}][${VERSION_A.handle}]`, '1, 3')).toBe('B [1, 3]');
  });

  it('takes out a handle cited in parentheses or with no brackets at all', () => {
    expect(citedSentence(`A runs 17.9.4a (${ACL_A.handle}).`, '3')).toBe('A runs 17.9.4a [3].');
    expect(citedSentence(`B holds 3 rules ${ACL_A.handle}.`, '3')).toBe('B holds 3 rules [3].');
    expect(citedSentence(`C holds 3 rules ${ACL_A.handle}, ${VERSION_A.handle}`, '3, 1')).toBe('C holds 3 rules [3, 1]');
    expect(citedSentence(`D (see ${ACL_A.handle}) holds 3 rules.`, '3')).toBe('D holds 3 rules [3].');
  });

  it('says under the label what a summary was not written from', () => {
    const pdf = made({ modelSummary: modelSummaryView({ ...summary, leftOutFacts: 40, withheldFacts: 1 }, true) });
    const page = summaryPage(pdf);
    expect(page).toMatch(/40 facts of the run were not sent/);
    expect(page).toMatch(/1 fact was not sent because it looked as if it held a secret/);
    expect(summaryPage(made({ modelSummary: modelSummaryView(summary, true) }))).not.toMatch(/were not sent|was not sent/);
  });

  it('leaves the other templates as they were', () => {
    const baseline = flat(reportPages(input()));
    expect(baseline).not.toContain('Collection run');
    expect(baseline).toContain('SW-119');
  });
});
