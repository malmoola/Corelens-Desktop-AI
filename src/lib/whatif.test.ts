import { describe, expect, it } from 'vitest';

import type { WhatIfAnswer } from './ipc';
import { changeLines, endingLabel, parseFlows, parseLinks, splitNames, whatIfMarkdown } from './whatif';

describe('what-if fields', () => {
  it('splits names on commas and lines', () => {
    expect(splitNames('DIST-1, DIST-2\n ACC-3 ,')).toEqual(['DIST-1', 'DIST-2', 'ACC-3']);
  });
  it('reads links as device and interface, and says which line has none', () => {
    const r = parseLinks('DIST-1 Po13\nACC-3:Gi1/0/1\nlonely');
    expect(r.links).toEqual([{ device: 'DIST-1', interface: 'Po13' }, { device: 'ACC-3', interface: 'Gi1/0/1' }]);
    expect(r.bad).toEqual(['lonely']);
  });
  it('reads flows as two ends', () => {
    const r = parseFlows('10.0.0.1 -> 203.0.113.10\nA B\nonly');
    expect(r.flows).toEqual([{ from: '10.0.0.1', to: '203.0.113.10' }, { from: 'A', to: 'B' }]);
    expect(r.bad).toEqual(['only']);
  });
  it('keeps indentation of change lines and drops blanks', () => {
    expect(changeLines('interface Vlan30\n  shutdown  \n\n')).toEqual(['interface Vlan30', '  shutdown']);
  });
  it('words an absent ending as no path', () => {
    expect(endingLabel(undefined)).toBe('no path');
    expect(endingLabel({ kind: 'denied', at: 'FW-1', policy: 'deny-dmz' })).toContain('FW-1');
  });
});

const answer: WhatIfAnswer = {
  op: 'change', limits: ['Collected rows only.'], run: { id: 'col-1', source: 'live', times: 'when the reply arrived' }, citedTo: 'command',
  change: { device: 'DIST-1', summary: '0 of 1 lines modelled; the rest not shown', modelled: 0, lines: 1, edits: [{ block: null, line: 'router bgp 65000', edits: [{ kind: 'unknown', reason: 'not a modelled kind' }], modelled: false, note: null }], routes: [] },
  down: { devices: [], links: [] }, prefixes: [], flows: [], withheld: [],
};

describe('what-if markdown', () => {
  it('puts the limits and k of n before anything else and never says nothing breaks', () => {
    const md = whatIfMarkdown(answer, 'What if: DIST-1');
    expect(md.indexOf('Collected rows only.')).toBeLessThan(md.indexOf('0 of 1 lines modelled'));
    expect(md.indexOf('0 of 1 lines modelled')).toBeLessThan(md.indexOf('Prefixes'));
    expect(md).toContain('not modelled');
    expect(md.toLowerCase()).not.toContain('nothing breaks');
  });
});
