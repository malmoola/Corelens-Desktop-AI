import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { applyBulk, bulkChanges, SessionEnginesView, type SessionEnginesViewProps } from './SessionEngineSettings';
import type { OsEngine, SessionEngineSwitch, ShadowPeriodLine } from '../lib/ipc';

const row = (os: string, engine: 'sidecar' | 'rust', environment = false, catalog: 'sidecar' | 'rust' = 'rust'): OsEngine => ({
  os, vendor: 'Vendor', name: os, catalog, chosen: engine === catalog ? null : engine, engine, rustSession: 'unverified', environment,
});
const PERIOD: ShadowPeriodLine[] = [
  { os: 'cisco_asa', runs: 2, cleanRuns: 1, mismatchedRuns: 1, failedRuns: 0, devices: 3, commands: 140, mismatches: 2, firstMs: 1, lastMs: 2 },
];
const none = () => {};
const render = (sw: SessionEngineSwitch, rows: OsEngine[], period: ShadowPeriodLine[] = PERIOD, more: Partial<SessionEnginesViewProps> = {}) => {
  const props: SessionEnginesViewProps = {
    sw, rows, period, problem: null, note: null, confirming: false,
    ticked: new Set(), bulkAsk: null, bulkNote: null,
    onSwitch: none, onChoose: none, onExport: none, onClearAsk: none, onClearYes: none, onClearNo: none,
    onTick: none, onTickAll: none, onBulk: none, onBulkYes: none, onBulkNo: none,
    ...more,
  };
  const host = markupOf(renderToStaticMarkup(<SessionEnginesView {...props} />));
  return host;
};

/** The markup's elements of one kind, with their attributes, read without a DOM. */
function markupOf(html: string) {
  const tags = (name: string) => [...html.matchAll(new RegExp(`<${name}\\b([^>]*)>`, 'g'))].map((m) => m[1] ?? '');
  return { html, tags };
}

const OFF: SessionEngineSwitch = { on: false, setting: false, variable: null };
const ON: SessionEngineSwitch = { on: true, setting: true, variable: null };

describe('Settings → Session engines', () => {
  it('starts with the switch that allows the Python sidecar, off by default, and says the Rust engine is the default', () => {
    const { html, tags } = render(OFF, [row('cisco_asa', 'rust'), row('cisco_ios', 'rust')]);
    const box = tags('input').find((a) => a.includes('data-field="session-engine-switch"')) ?? '';
    expect(box).toContain('type="checkbox"');
    expect(box).not.toContain('checked');
    expect(box).not.toContain('disabled');
    expect(html).toContain('Let me use the Python sidecar');
    expect(html).not.toContain('Let me use the Rust session engine');
    expect(html.indexOf('Let me use the Python sidecar')).toBeLessThan(html.indexOf('The Rust session engine is the default for every OS it drives'));
    expect(html).toContain('data-switch="off"');
  });

  it('marks as the default the engine each OS’s catalog names', () => {
    const { html } = render(ON, [row('cisco_asa', 'sidecar', false, 'sidecar'), row('cisco_ios', 'rust')]);
    const rowOf = (os: string) => html.slice(html.indexOf(`data-os="${os}"`), html.indexOf('</tr>', html.indexOf(`data-os="${os}"`)));
    expect(rowOf('cisco_asa')).toContain('>Python sidecar (default)</option>');
    expect(rowOf('cisco_asa')).toContain('>Rust session engine</option>');
    expect(rowOf('cisco_ios')).toContain('>Python sidecar</option>');
    expect(rowOf('cisco_ios')).toContain('>Rust session engine (default)</option>');
  });

  it('says why an OS the Rust engine does not drive yet is on the Python sidecar, and only for that OS', () => {
    for (const sw of [OFF, ON]) {
      const { html } = render(sw, [row('cisco_asa', 'sidecar', false, 'sidecar'), row('cisco_ios', 'rust')]);
      const rowOf = (os: string) => html.slice(html.indexOf(`data-os="${os}"`), html.indexOf('</tr>', html.indexOf(`data-os="${os}"`)));
      expect(rowOf('cisco_asa')).toContain('data-hint="engine-not-driven"');
      expect(rowOf('cisco_asa')).toContain('The Rust session engine does not drive this OS yet, so it uses the Python sidecar.');
      expect(rowOf('cisco_ios')).not.toContain('data-hint="engine-not-driven"');
    }
  });

  it('off, every OS is shown on its default engine, the Rust one, with its choice disabled and a note saying why', () => {
    const { html, tags } = render(OFF, [row('cisco_asa', 'rust'), row('cisco_ios', 'rust')]);
    const selects = tags('select');
    expect(selects).toHaveLength(2);
    expect(selects.every((a) => a.includes('disabled'))).toBe(true);
    expect(html).toContain('data-hint="engines-off"');
    expect(html).toContain('Off, so every OS uses its default engine, the Rust session engine where it drives the OS');
    expect(html).not.toContain('data-hint="engine-switch-variable"');
  });

  it('off, the compare period stays readable, and its export and Clear are offered', () => {
    const { html, tags } = render(OFF, [row('cisco_asa', 'sidecar')]);
    expect(html).toContain('data-region="compare-period"');
    const buttons = tags('button');
    const exp = buttons.find((a) => a.includes('session-shadow-export')) ?? '';
    const clear = buttons.find((a) => a.includes('session-shadow-clear')) ?? '';
    expect(exp).not.toContain('disabled');
    expect(clear).not.toContain('disabled');
  });

  it('on, each OS can be chosen and no off note is shown', () => {
    const { html, tags } = render(ON, [row('cisco_asa', 'rust'), row('cisco_ios', 'sidecar')]);
    const box = tags('input').find((a) => a.includes('data-field="session-engine-switch"')) ?? '';
    expect(box).toContain('checked');
    expect(box).not.toContain('disabled');
    expect(tags('select').some((a) => a.includes('disabled'))).toBe(false);
    expect(html).not.toContain('data-hint="engines-off"');
    expect(html).toContain('data-switch="on"');
  });

  it('turned on by the start-up variable, the switch shows on, cannot be turned off here, and says why', () => {
    for (const variable of ['choose', 'rust'] as const) {
      const rust = variable === 'rust';
      const { html, tags } = render({ on: true, setting: false, variable }, [row('cisco_asa', rust ? 'rust' : 'sidecar', rust)]);
      const box = tags('input').find((a) => a.includes('data-field="session-engine-switch"')) ?? '';
      expect(box).toContain('checked');
      expect(box).toContain('disabled');
      expect(html).toContain('data-hint="engine-switch-variable"');
      expect(html).toContain(`CORELENS_SESSION_ENGINE=${variable}`);
      expect(html).not.toContain('data-hint="engines-off"');
      expect(html.includes('data-hint="engines-environment"')).toBe(rust);
    }
  });

  it('offers a tick per OS and one for every OS, and the bulk changes, all disabled while off', () => {
    const { html, tags } = render(OFF, [row('cisco_asa', 'sidecar'), row('cisco_ios', 'sidecar')]);
    const ticks = tags('input').filter((a) => a.includes('data-field="session-engine-tick"'));
    const all = tags('input').filter((a) => a.includes('data-field="session-engine-tick-all"'));
    expect(ticks).toHaveLength(2);
    expect(all).toHaveLength(1);
    expect([...ticks, ...all].every((a) => a.includes('disabled'))).toBe(true);
    expect(ticks[0]).toContain('aria-label="Choose Vendor cisco_asa"');
    const bulk = tags('button').filter((a) => /data-action="engine-bulk-(sidecar|default)"/.test(a));
    expect(bulk).toHaveLength(2);
    expect(bulk.every((a) => a.includes('disabled'))).toBe(true);
    expect(html).toContain('data-region="session-engine-bulk"');
    expect(html).toContain('Change every OS:');
  });

  it('on, the ticks and the bulk changes can be used, and the toolbar counts what is ticked', () => {
    const { html, tags } = render(ON, [row('cisco_asa', 'sidecar'), row('cisco_ios', 'sidecar'), row('fortios', 'sidecar')], PERIOD, { ticked: new Set(['cisco_asa', 'fortios']) });
    const ticks = tags('input').filter((a) => a.includes('data-field="session-engine-tick"'));
    expect(ticks.every((a) => !a.includes('disabled'))).toBe(true);
    expect(ticks.filter((a) => a.includes('checked'))).toHaveLength(2);
    expect(tags('button').filter((a) => /engine-bulk-/.test(a)).every((a) => !a.includes('disabled'))).toBe(true);
    expect(html).toContain('Change the 2 ticked OSes:');
    expect(render(ON, [row('cisco_asa', 'sidecar')], PERIOD, { ticked: new Set(['cisco_asa']) }).html).toContain('Change the 1 ticked OS:');
  });

  it('set by the start-up variable to rust, nothing can be ticked or changed in bulk', () => {
    const { tags } = render({ on: true, setting: false, variable: 'rust' }, [row('cisco_asa', 'rust', true), row('cisco_ios', 'rust', true)]);
    expect(tags('input').filter((a) => /session-engine-tick/.test(a)).every((a) => a.includes('disabled'))).toBe(true);
    expect(tags('button').filter((a) => /engine-bulk-/.test(a)).every((a) => a.includes('disabled'))).toBe(true);
  });

  it('asks before putting several OSes on the Python sidecar', () => {
    const { html } = render(ON, [row('cisco_asa', 'rust'), row('cisco_ios', 'rust')], PERIOD, { bulkAsk: { oses: ['cisco_asa', 'cisco_ios'] } });
    expect(html).toContain('data-region="engine-bulk-confirm"');
    expect(html).toContain('Put 2 OSes on the Python sidecar?');
    expect(html).not.toContain('met a real device');
    expect(html).toContain('data-action="engine-bulk-yes"');
  });

  it('while it asks, the ticks are held, so the question and what it sends stay the OSes it named', () => {
    const { tags } = render(ON, [row('cisco_asa', 'sidecar'), row('cisco_ios', 'sidecar'), row('fortios', 'sidecar')], PERIOD,
      { ticked: new Set(['cisco_asa', 'cisco_ios']), bulkAsk: { oses: ['cisco_asa', 'cisco_ios'] } });
    const ticks = tags('input').filter((a) => /data-field="session-engine-tick(-all)?"/.test(a));
    expect(ticks).toHaveLength(4);
    expect(ticks.every((a) => a.includes('disabled'))).toBe(true);
  });

  it('says nothing about whether an OS’s Rust session has met a real device', () => {
    const { html } = render(ON, [row('cisco_asa', 'rust'), row('cisco_ios', 'rust'), row('fortios', 'sidecar')]);
    expect(html).not.toMatch(/unverified|met a real device|data-verification/i);
    expect(html).not.toContain('Rust engine’s session');
  });
});

describe('a change to several OSes at once', () => {
  // cisco_asa and fortios on the Rust engine, their default; cisco_ios
  // chosen back to the sidecar; aoss an OS the Rust engine does not drive
  // yet, on the sidecar as its catalog says; panos such an OS chosen onto
  // the Rust engine.
  const rows = [row('cisco_asa', 'rust'), row('cisco_ios', 'sidecar'), row('fortios', 'rust'), row('aoss', 'sidecar', false, 'sidecar'), row('panos', 'rust', false, 'sidecar')];

  it('to the Python sidecar moves only what is not on it already, and keeps no choice equal to the catalog', () => {
    // panos's catalog says sidecar and a person chose the Rust engine: to
    // the sidecar is its catalog's own again, so that choice goes.
    expect(bulkChanges(rows, null, 'sidecar')).toEqual(['cisco_asa', 'fortios', 'panos']);
    expect(bulkChanges(rows, new Set(['cisco_ios', 'fortios', 'aoss']), 'sidecar')).toEqual(['fortios']);
  });

  it('back to the default only touches the OSes with a choice kept', () => {
    expect(bulkChanges(rows, null, 'default')).toEqual(['cisco_ios', 'panos']);
    expect(bulkChanges(rows, new Set(['cisco_asa']), 'default')).toEqual([]);
  });

  it('sends one change for every OS, then reads the list again once it is answered', async () => {
    const calls: string[] = [];
    const ok = await applyBulk(['cisco_ios', 'fortios'], 'sidecar', {
      setMany: (oses, engine) => { calls.push(`set ${oses.join(',')} ${engine}`); return Promise.resolve([]); },
      reload: () => calls.push('reload'),
      fail: () => calls.push('fail'),
    });
    expect(ok).toBe(true);
    expect(calls).toEqual(['set cisco_ios,fortios sidecar', 'reload']);
  });

  it('a refusal is shown, the list read again, and nothing claimed as done', async () => {
    const calls: string[] = [];
    const ok = await applyBulk(['cisco_ios'], null, {
      setMany: () => Promise.reject(new Error('Choosing a session engine is off')),
      reload: () => calls.push('reload'),
      fail: (e) => calls.push(`fail ${e instanceof Error ? e.message : String(e)}`),
    });
    expect(ok).toBe(false);
    expect(calls).toEqual(['fail Choosing a session engine is off', 'reload']);
  });
});
