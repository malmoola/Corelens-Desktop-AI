/**
 * The diagram's floor: the dock gives way first, then the strip's rows.
 */
import { describe, expect, it } from 'vitest';

import { diagramRoom } from './diagramRoom';

describe('the height the diagram keeps', () => {
  it('leaves an ordinary window as it is', () => {
    const r = diagramRoom({ body: 860, rem: 13, strip: 36, row: 32, below: 'dock' });
    expect(r.oneRow).toBe(false);
    expect(r.main).toBeLessThan(860 - 20 * 13);
  });

  it('asks the dock for its height before the strip for its rows', () => {
    // Three rows, and room for them once the dock is less tall.
    const r = diagramRoom({ body: 900, rem: 20, strip: 150, row: 49, below: 'dock' });
    expect(r.oneRow).toBe(false);
    expect(900 - r.main).toBeGreaterThanOrEqual(12 * 20);
  });

  it('keeps the strip to one row where the dock has no more to give', () => {
    for (const body of [720, 620]) {
      const r = diagramRoom({ body, rem: 26, strip: 195, row: 64, below: 'dock' });
      expect(r.oneRow, String(body)).toBe(true);
      expect(r.main - 64, 'a third of the body, and the page tabs').toBeGreaterThanOrEqual(body / 3);
      expect(body - r.main, 'and the dock keeps as much as the diagram').toBeGreaterThanOrEqual(r.main - 64);
    }
  });

  it('counts a folded dock as the strip it is', () => {
    expect(diagramRoom({ body: 620, rem: 26, strip: 195, row: 64, below: 80 }).oneRow).toBe(false);
    expect(diagramRoom({ body: 420, rem: 26, strip: 195, row: 64, below: 80 }).oneRow).toBe(true);
  });

  it('never folds a strip that is one row already', () => {
    expect(diagramRoom({ body: 200, rem: 26, strip: 66, row: 64, below: 'dock' }).oneRow).toBe(false);
  });
});
