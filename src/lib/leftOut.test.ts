import { describe, expect, it } from 'vitest';

import { leftOutGroups, leftOutLine } from './leftOut';
import type { LeftOut } from './ipc';

// A run that stopped at its device limit read as an ordinary "Collected
// 500 devices": the reason kept for every address it did not go to was
// shown nowhere.
const left = (over: Partial<LeftOut> = {}): LeftOut => ({
  deviceLimit: 500,
  notFollowed: [
    { address: '192.0.2.201', reason: 'the limit of 500 devices was reached' },
    { address: '192.0.2.202', reason: 'the limit of 500 devices was reached' },
    { address: '192.0.2.40', reason: 'more than 4 hop(s) from a seed' },
    { address: 'PRINTER-EXAMPLE', reason: 'no address to reach it on' },
  ],
  ...over,
});

describe('what a run says about what it did not visit', () => {
  it('says so in one line when the device limit cut it short', () => {
    expect(leftOutLine(left())).toBe('Stopped at the limit of 500 devices: 2 addresses were waiting and were not visited.');
    expect(leftOutLine(left({ notFollowed: [{ address: '192.0.2.201', reason: 'the limit of 500 devices was reached' }] }))).toBe(
      'Stopped at the limit of 500 devices: 1 address was waiting and was not visited.',
    );
  });

  it('says nothing of a limit that was not what ended it', () => {
    expect(leftOutLine(left({ deviceLimit: null }))).toBeNull();
    expect(leftOutLine(undefined)).toBeNull();
    expect(leftOutLine({ deviceLimit: null, notFollowed: [] })).toBeNull();
  });

  it('lists the addresses by why each was not visited, the largest group first', () => {
    expect(leftOutGroups(left())).toEqual([
      { reason: 'The limit of 500 devices was reached', addresses: ['192.0.2.201', '192.0.2.202'] },
      { reason: 'More than 4 hop(s) from a seed', addresses: ['192.0.2.40'] },
      { reason: 'No address to reach it on', addresses: ['PRINTER-EXAMPLE'] },
    ]);
    expect(leftOutGroups(undefined)).toEqual([]);
  });
});
