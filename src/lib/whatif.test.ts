import { describe, expect, it } from 'vitest';

import type { WhatIfAnswer } from './ipc';
import { changeLines, endingLabel, parseFlows, parseLinks, splitNames, whatIfAskRequest, whatIfMarkdown } from './whatif';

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
    const md = whatIfMarkdown(answer, 'What if: DIST-1', '2026-11-30 09:00:00');
    expect(md.indexOf('Collected rows only.')).toBeLessThan(md.indexOf('0 of 1 lines modelled'));
    expect(md.indexOf('0 of 1 lines modelled')).toBeLessThan(md.indexOf('Prefixes'));
    expect(md).toContain('not modelled');
    expect(md.toLowerCase()).not.toContain('nothing breaks');
  });
  it('does not give an all-clear for prefixes or flows when not every line was modelled', () => {
    const md = whatIfMarkdown(answer, 'What if: DIST-1', '2026-11-30 09:00:00');
    expect(md).not.toContain('No prefix loses its way');
    expect(md).not.toContain('No flow was traced.');
    expect(md).toContain('Not every line is modelled, so a short or empty result below is not an all-clear');
  });
  it('still says no prefix loses its way when every line was modelled', () => {
    const all: WhatIfAnswer = { ...answer, change: { ...answer.change!, summary: '1 of 1 lines modelled', modelled: 1, edits: [{ block: null, line: 'ip route 10.9.0.0 255.255.0.0 10.0.0.1', edits: [], modelled: true, note: null }] } };
    expect(whatIfMarkdown(all, 'What if: DIST-1', '2026-11-30 09:00:00')).toContain('No prefix loses its way');
  });
  it('writes why a line is not modelled, and the routes a change adds or removes with their cites', () => {
    const withRoute: WhatIfAnswer = {
      ...answer,
      change: {
        ...answer.change!, lines: 2,
        edits: [...answer.change!.edits, { block: null, line: 'ip route 10.9.0.0 255.255.0.0 10.0.0.1', edits: [], modelled: true, note: null }],
        routes: [
          { vrf: 'default', prefix: '10.9.0.0/16', change: 'added', line: 'ip route 10.9.0.0 255.255.0.0 10.0.0.1', cites: [{ device: 'DIST-1', command: 'ip route 10.9.0.0 255.255.0.0 10.0.0.1', at: null, when: 'proposed', proposed: true }] },
          { vrf: 'default', prefix: '10.8.0.0/16', change: 'removed', line: 'no ip route 10.8.0.0 255.255.0.0 10.0.0.2', cites: [{ device: 'DIST-1', command: 'show ip route', at: 1, when: '2026-12-01 10:00' }] },
        ],
      },
    };
    const md = whatIfMarkdown(withRoute, 'What if: DIST-1', '2026-11-30 09:00:00');
    // The run is named by when it was taken, never by the id it is kept under.
    expect(md).toContain('The collection run of 2026-11-30 09:00:00.');
    expect(md).not.toContain('col-1');
    expect(md).toContain('not a modelled kind');
    expect(md).toContain('Routes the change adds or removes');
    expect(md).toMatch(/added 10\.9\.0\.0\/16 \(default\).*proposed, not collected/);
    expect(md).toMatch(/removed 10\.8\.0\.0\/16 \(default\).*DIST-1: show ip route \(2026-12-01 10:00\)/);
  });
});

describe('what-if ask request', () => {
  it('names the run the engineer picked and the flows they entered', () => {
    const r = whatIfAskRequest({ mode: 'failure', run: 'col-1', runNamed: '2026-11-30 09:00:00', devices: ['DIST-1'], links: [], device: '', lines: [], flows: [{ from: '10.0.0.1', to: '203.0.113.10' }] });
    // The tool is asked by the id; the person reads the name before it.
    expect(r).toContain('the collection run of 2026-11-30 09:00:00 (run_id col-1)');
    expect(r).not.toContain('newest');
    expect(r).toContain('10.0.0.1 -> 203.0.113.10');
    const c = whatIfAskRequest({ mode: 'change', run: 'col-1', runNamed: '2026-11-30 09:00:00', devices: [], links: [], device: 'DIST-1', lines: ['interface Vlan30', '  shutdown'], flows: [] });
    expect(c).toContain('col-1');
    expect(c).not.toContain('newest');
    expect(c).toContain('  shutdown');
  });
  it('says the newest run only when none is picked', () => {
    expect(whatIfAskRequest({ mode: 'failure', run: '', runNamed: '', devices: ['DIST-1'], links: [], device: '', lines: [], flows: [] })).toContain('newest');
  });
});
