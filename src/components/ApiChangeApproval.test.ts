import { describe, expect, it } from 'vitest';

import type { ApiChange } from '../lib/ipc';
import { mayRollBack, rollbackOf } from './ApiChangeApproval';

describe('how an API change is rolled back, as the dialog says it', () => {
  it('names the read a PUT or a DELETE is put back from where it is not the path itself', () => {
    const put = rollbackOf({ method: 'PUT', path: '/networks/N_1/a', read: '/networks/N_1/a?fields=all', what: '' });
    expect(put).toContain('GET /networks/N_1/a?fields=all');
    expect(rollbackOf({ method: 'PUT', path: '/networks/N_1/a', read: null, what: '' })).not.toContain('GET');
    expect(rollbackOf({ method: 'DELETE', path: '/networks/N_1/b', read: '/networks/N_1/b?x=1', what: '' })).toContain('GET /networks/N_1/b?x=1');
  });

  it('offers Roll back on a change made but unverified or not deployed, and while a redeploy is owed', () => {
    const c = (status: ApiChange['status'], applied: number, redeployPending = false) =>
      ({ status, applied, redeployPending }) as unknown as ApiChange;
    expect(mayRollBack(c('unverified', 1))).toBe(true);
    expect(mayRollBack(c('notDeployed', 1))).toBe(true);
    expect(mayRollBack(c('rollbackFailed', 0, true))).toBe(true);
    expect(mayRollBack(c('rollbackFailed', 0))).toBe(false);
    expect(mayRollBack(c('failed', 2))).toBe(false);
  });
});
