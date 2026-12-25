/**
 * What the status line says after a layout.
 */
import { describe, expect, it } from 'vitest';

import { arrangeByLayerMessage, layoutMessage, tidyMessage } from './arrangeMessages';

describe('Arrange by layer’s message', () => {
  const nothing = { moved: 0, tiers: 0, locked: 0, pinned: 0, scope: 'page' as const };

  it('says what was arranged, what stayed, and that Undo puts it back', () => {
    // A page with no way out drawn is told of none.
    expect(arrangeByLayerMessage({ moved: 2, tiers: 2, locked: 0, pinned: 0, scope: 'page', wayOut: false })).toMatch(/^Arranged 2 devices into 2 layers\. /);
    const m = arrangeByLayerMessage({ moved: 12, tiers: 3, locked: 1, pinned: 2, scope: 'page' });
    expect(m).toContain('Arranged 12 devices into 3 layers');
    expect(m).toContain('2 devices you moved by hand stayed put.');
    expect(m).toContain('Undo puts it back.');
  });

  it('says the page is already arranged this way when nothing had to move', () => {
    expect(arrangeByLayerMessage({ ...nothing, tiers: 3, already: true })).toBe('This page is already laid out this way. Nothing was moved.');
    expect(arrangeByLayerMessage({ ...nothing, tiers: 3, scope: 'selection', already: true })).toBe('The selection is already laid out this way. Nothing was moved.');
  });

  it('says so when everything was placed by hand, and when there is nothing on the page', () => {
    expect(arrangeByLayerMessage({ ...nothing, pinned: 4 })).toBe('Everything here was placed by hand. Unpin moved devices to arrange them again.');
    expect(arrangeByLayerMessage(nothing)).toBe('Nothing to arrange on this page.');
  });
});

describe('Tidy’s message', () => {
  it('says there was nothing to tidy, or what was tidied without rearranging', () => {
    expect(tidyMessage({ moved: 0, rows: 4, locked: 0 })).toMatch(/^Nothing to tidy/);
    const m = tidyMessage({ moved: 3, rows: 2, locked: 1 });
    expect(m).toContain('Tidied 3 devices across 2 rows. Nothing was rearranged.');
    expect(m).toContain('left alone');
  });
});

describe('Tidy’s message on a page with no rows', () => {
  it('does not say that rows are straight, and names the layout that makes them', () => {
    const nothing = tidyMessage({ moved: 0, rows: 31, locked: 0, noRows: true });
    expect(nothing).not.toContain('rows are straight');
    expect(nothing).toContain('no rows here to straighten');
    expect(nothing).toContain('Arrange by layer');
    const some = tidyMessage({ moved: 2, rows: 640, locked: 0, noRows: true });
    expect(some).toContain('Moved 2 devices');
    expect(some).not.toContain('640');
    expect(some).toContain('Arrange by layer');
  });
});

describe('the hub and spoke and mesh layouts’ message', () => {
  const nothing = { moved: 0, locked: 0, pinned: 0, scope: 'page' as const };

  it('says the page is already laid out this way when the same layout is asked for again', () => {
    const m = layoutMessage({ ...nothing, already: true });
    expect(m).toBe('This page is already laid out this way. Nothing was moved.');
    expect(layoutMessage({ ...nothing, scope: 'selection', already: true })).toBe('The selection is already laid out this way. Nothing was moved.');
  });

  it('still says there is nothing to lay out on a page with nothing on it', () => {
    expect(layoutMessage(nothing)).toBe('Nothing to lay out.');
  });
});
