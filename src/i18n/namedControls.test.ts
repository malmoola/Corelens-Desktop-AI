import { describe, expect, it } from 'vitest';

import { en } from './en';
import { t } from './index';

/**
 * A message that tells the person what to press, or where something is,
 * names a thing the window has.
 *
 * Discover's button is Discover, the one that starts a collection, and the
 * collector's runs are under its Advanced step. Messages written while the button was Collect and the view
 * was a tab of its own went on sending people to look for both.
 */
describe('messages that name a control', () => {
  const all: [string, string][] = Object.entries(en).flatMap(([key, value]): [string, string][] =>
    typeof value === 'string' ? [[key, value]] : Object.values(value as Record<string, string>).map((text): [string, string] => [key, text]),
  );

  it('names no Collect button and no Collect tab', () => {
    const wrong = all
      .filter(([, text]) => /\bpress(?:es|ed)? Collect\b|\bCollect is pressed\b|\bthe Collect tab\b/i.test(text))
      .map(([key]) => key);
    expect(wrong).toEqual([]);
  });

  it('tells the reader of the not-followed list to press Discover, the one button that starts a collection', () => {
    expect(t('unreached.help', { button: t('discover.run') })).toContain('press Discover.');
    expect(t('unreached.added', { count: 1, button: t('discover.run') })).toBe('1 address added to the seeds. Press Discover to visit it.');
    expect(t('unreached.added', { count: 2, button: t('discover.run') })).toBe('2 addresses added to the seeds. Press Discover to visit them.');
  });

  it('names no Start collection button: Discover starts every collection', () => {
    const wrong = all.filter(([, text]) => /\bStart collection\b/.test(text)).map(([key]) => key);
    expect(wrong).toEqual([]);
  });

  it('hands a sweep over to the button Discover devices has', () => {
    expect(t('sweep.handedOver', { count: 3 })).toBe('3 addresses handed to Discover devices. Choose the login and press Discover.');
    expect(t('sweep.toDiscoverHint')).toContain('Nothing is sent until Discover is pressed there.');
  });

  it('says where a finished collection is kept: under Advanced', () => {
    const said = t('discover.collected', { devices: '2 devices', failed: 1, run: 'col-1' });
    expect(said).toContain('Collected 2 devices, 1 failed');
    expect(said).toContain('under Advanced');
  });

  it('sends a trace with no run to Discover devices, and to the Routing table tick only under the engine that reads it', () => {
    const said = t('trace.needCrawl');
    expect(said).toContain('Run Discover devices first');
    expect(said).not.toMatch(/Run Discover devices with .Routing table. ticked first/);
    expect(said).toContain('classic crawler');
  });
});
