import { describe, expect, it } from 'vitest';

import { t } from '../i18n';
import { activityInvestigation, activityOutcomeKey } from './aiActivity';

describe('activityOutcomeKey', () => {
  it('names every outcome a row can have, a refusal apart from a failure', () => {
    for (const outcome of ['ok', 'error', 'withheld', 'refused'] as const) {
      const key = activityOutcomeKey(outcome);
      expect(t(key)).not.toBe(key);
    }
    expect(t(activityOutcomeKey('refused'))).not.toBe(t(activityOutcomeKey('error')));
  });

  it('shows an outcome it does not know as a failure rather than as its key', () => {
    expect(activityOutcomeKey('something-new' as never)).toBe('ai.outcome.error');
  });
});

describe('activityInvestigation', () => {
  it('gives the investigation a row was part of', () => {
    expect(activityInvestigation({ investigationId: 'inv-7' })).toBe('inv-7');
  });
  it('gives nothing for a call that was part of none or a row written before it was kept', () => {
    expect(activityInvestigation({ investigationId: '' })).toBeNull();
    expect(activityInvestigation({ investigationId: null })).toBeNull();
  });
});
