import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { SessionEnginesView, type SessionEnginesViewProps } from './SessionEngineSettings';
import type { OsEngine, SessionEngineSwitch, ShadowPeriodLine } from '../lib/ipc';

const row = (os: string, engine: 'sidecar' | 'rust', environment = false): OsEngine => ({
  os, vendor: 'Vendor', name: os, catalog: 'sidecar', chosen: engine === 'rust' ? 'rust' : null, engine, rustSession: 'unverified', environment,
});
const PERIOD: ShadowPeriodLine[] = [
  { os: 'cisco_asa', runs: 2, cleanRuns: 1, mismatchedRuns: 1, failedRuns: 0, devices: 3, commands: 140, mismatches: 2, firstMs: 1, lastMs: 2 },
];
const none = () => {};
const render = (sw: SessionEngineSwitch, rows: OsEngine[], period: ShadowPeriodLine[] = PERIOD) => {
  const props: SessionEnginesViewProps = {
    sw, rows, period, problem: null, note: null, confirming: false,
    onSwitch: none, onChoose: none, onExport: none, onClearAsk: none, onClearYes: none, onClearNo: none,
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
  it('starts with the switch, off by default, and the hint about the sidecar under it', () => {
    const { html, tags } = render(OFF, [row('cisco_asa', 'sidecar'), row('cisco_ios', 'sidecar')]);
    const box = tags('input').find((a) => a.includes('data-field="session-engine-switch"')) ?? '';
    expect(box).toContain('type="checkbox"');
    expect(box).not.toContain('checked');
    expect(box).not.toContain('disabled');
    expect(html).toContain('Let me use the Rust session engine');
    expect(html.indexOf('Let me use the Rust session engine')).toBeLessThan(html.indexOf('the Python sidecar, which every OS uses unless you choose otherwise'));
    expect(html).toContain('data-switch="off"');
  });

  it('off, every OS is shown on the sidecar with its choice disabled and a note saying why', () => {
    const { html, tags } = render(OFF, [row('cisco_asa', 'sidecar'), row('cisco_ios', 'sidecar')]);
    const selects = tags('select');
    expect(selects).toHaveLength(2);
    expect(selects.every((a) => a.includes('disabled'))).toBe(true);
    expect(html).toContain('data-hint="engines-off"');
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
    expect(html).toContain('data-hint="engine-unverified"');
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
});
