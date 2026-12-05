/**
 * What the status line says after a layered (ELK) layout.
 */
import { describe, expect, it } from 'vitest';

import { elkLayoutMessage } from './arrangeMessages';

const done = { outcome: 'done' as const, moved: 12, tiers: 3, locked: 0, pinned: 0, scope: 'page' as const };

describe('the layered (ELK) layout’s message', () => {
  it('says nothing of crossings when ELK did as well as Arrange by layer', () => {
    const m = elkLayoutMessage({ ...done, crossings: 4, layerCrossings: 9 });
    expect(m).toContain('Laid out 12 devices');
    expect(m).not.toContain('Arrange by layer');
  });

  it('says when Arrange by layer’s order was kept', () => {
    expect(elkLayoutMessage({ ...done, crossings: 7, layerCrossings: 7, reordered: true })).toContain('keeps Arrange by layer’s order');
  });

  it('says when Arrange by layer would still cross fewer links', () => {
    expect(elkLayoutMessage({ ...done, crossings: 11, layerCrossings: 9 })).toContain('Arrange by layer crosses fewer links on this page (9 against 11)');
  });

  it('says why nothing moved when a device would have changed section', () => {
    expect(elkLayoutMessage({ ...done, moved: 0, outcome: 'noRoom' })).toMatch(/^Nothing was moved: .*section/);
  });
});
