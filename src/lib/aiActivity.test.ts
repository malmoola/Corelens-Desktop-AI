import { describe, expect, it } from 'vitest';

import { t } from '../i18n';
import { activityOutcomeKey } from './aiActivity';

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
