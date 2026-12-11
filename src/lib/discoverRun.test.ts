import { describe, expect, it } from 'vitest';

import { t } from '../i18n';
import { reasonFor } from './discoverRun';

describe('reasonFor', () => {
  it('says a lost connection in its own words, not as a timeout or a bare code', () => {
    expect(reasonFor('connection')).toBe(t('discover.failure.connection'));
    expect(reasonFor('connection')).not.toBe(reasonFor('timeout'));
    expect(reasonFor('connection')).not.toContain('connection lost:');
    expect(reasonFor('connection')).not.toBe(t('discover.failure.other', { code: 'connection' }));
  });

  it('names every code the collector reports', () => {
    for (const code of ['auth', 'host_key', 'timeout', 'connection', 'unrecognised', 'sidecar', 'store', 'budget']) {
      expect(reasonFor(code)).not.toBe(t('discover.failure.other', { code }));
    }
  });

  it('says a device out of time ran out of what Give up after allows, and that what it answered is kept', () => {
    expect(reasonFor('budget')).toContain('Give up after');
    expect(reasonFor('budget')).toContain('kept');
    expect(reasonFor('budget')).not.toBe(reasonFor('timeout'));
  });
});
