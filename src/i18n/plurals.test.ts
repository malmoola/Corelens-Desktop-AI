/**
 * A count and its noun agree: "1 device", never "1 devices".
 *
 * A message with a number set beside a plural noun reads wrong the day the
 * number is one. Such a message is a plural object, or takes the number
 * with its noun as one of the `plural.*` phrases.
 */
import { describe, expect, it } from 'vitest';

import { sweptLine } from '../lib/subnetScan';
import { en } from './en';
import { t } from './index';

const NOUNS = 'devices|links|ports|commands|tables|rows|addresses|hosts|routes|files|hops|entries|neighbours|interfaces|switches|members|captures|runs|subnets|records|lines|models|pages|projects|checks|changes|findings|racks|logins|cables|results|networks|sites|VLANs|items|boxes';

/** Where the number is a limit, a total or a setting that is never one. */
const NEVER_ONE = new Set([
  'canvas.hopsOff', 'iconLibrary.why.archiveTooManyFiles', 'endpoints.unusedSummary', 'timeline.pins', 'diagnose.meraki.tooMany',
  'diagnose.budgetLow', 'canvasTools.meshLimit', 'lab.splitDone', 'dryRun.collectorRangeSwept', 'aiSettings.cloudModelLocalOnly', 'aiSettings.cloudModel',
  'discover.seedsLeftOut',
]);
/** Messages whose second number is the one their form is chosen by, given
 *  again as it is written. */
const SAME_NUMBER = /^(intents\.compare\.|iconLibrary\.note\.notShapes$)/;

describe('a number beside a noun', () => {
  it('is said by a plural, in every message', () => {
    const beside = new RegExp(`\\{\\w+\\} (${NOUNS})\\b`);
    const wrong = Object.entries(en).filter(([k, v]) => typeof v === 'string' && beside.test(v) && !NEVER_ONE.has(k)).map(([k]) => k);
    expect(wrong).toEqual([]);
  });

  it('is said by its own plural where a message has a second number', () => {
    // The form is chosen by {count}; any other number beside a noun in it
    // is one some day as well.
    const beside = new RegExp(`\\{(?!count\\})\\w+\\} (${NOUNS})\\b`);
    const wrong = Object.entries(en).filter(([k, v]) => typeof v === 'object' && Object.values(v).some((form) => beside.test(form)) && !NEVER_ONE.has(k) && !SAME_NUMBER.test(k)).map(([k]) => k);
    expect(wrong).toEqual([]);
  });

  it('is one device, one command, one row, one address', () => {
    expect(t('collect.finished', { devices: t('plural.device', { count: 1 }), failed: 0 })).toBe('Finished: 1 device, 0 failed');
    expect(t('trace.source', { devices: t('plural.device', { count: 1 }), withRoutes: 1 })).toMatch(/^1 device in this run, 1 with/);
    expect(sweptLine({ subnet: '192.0.2.7/32', tried: 1, answered: 0 })).toMatch(/its one address did not answer/);
    expect(sweptLine({ subnet: '192.0.2.7/32', tried: 1, answered: 1 })).toMatch(/1 of 1 address answered on the login port, and is logged/);
  });
});
