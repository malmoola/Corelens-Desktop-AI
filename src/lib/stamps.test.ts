import { describe, expect, it } from 'vitest';

import { restamp, restampEvidence } from './stamps';
import { formatTime } from './timeFormat';

const dtg = (ms: number, seconds?: boolean) => formatTime(ms, 'dtg-zulu', seconds);

describe('the moments in a sentence the backend wrote', () => {
  it('are written the way the Times setting says, with seconds only where given', () => {
    expect(restamp('the collection run of 2026-01-31 12:07 UTC, read at 2026-01-31 12:07:22 UTC.', dtg)).toBe(
      `the collection run of ${dtg(Date.UTC(2026, 0, 31, 12, 7), false)}, read at ${dtg(Date.UTC(2026, 0, 31, 12, 7, 22), true)}.`,
    );
  });

  it('leaves what is no moment, and what a device wrote', () => {
    expect(restamp('192.0.2.1 on 2026-01-31', dtg)).toBe('192.0.2.1 on 2026-01-31');
    expect(restampEvidence('%SYS-5: set at 2026-01-31 12:07:22 UTC', dtg)).toBe('%SYS-5: set at 2026-01-31 12:07:22 UTC');
    expect(restampEvidence('0.0.0.0/0 goes to Null0, as collected 2026-01-31 12:07 UTC', dtg)).toBe(`0.0.0.0/0 goes to Null0, as collected ${dtg(Date.UTC(2026, 0, 31, 12, 7), false)}`);
  });
});
