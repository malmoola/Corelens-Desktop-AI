/**
 * A row gives way one step at a time, in the order it names, and stops at
 * the first step it fits at.
 */
import { describe, expect, it } from 'vitest';

import { fitRow } from './stripFit';

/** A row that needs `needs` of room and has `room`; each step it has given
 *  way frees what `frees` says for it. */
function row(needs: number, room: number, frees: Record<string, number>) {
  let fit: string | null = null;
  const order = Object.keys(frees);
  const freed = () => (fit === null ? 0 : order.slice(0, order.indexOf(fit) + 1).reduce((sum, step) => sum + frees[step]!, 0));
  const el = {
    removeAttribute: (name: string) => { if (name === 'data-fit') fit = null; },
    setAttribute: (name: string, value: string) => { if (name === 'data-fit') fit = value; },
  } as unknown as HTMLElement;
  return { el, fits: () => needs - freed() <= room, at: () => fit };
}

const STEPS = ['snug', 'tight', 'bare'] as const;
const FREES = { snug: 50, tight: 80, bare: 120 };

describe('a row fitted to its room', () => {
  it('is drawn whole where it fits', () => {
    const r = row(400, 400, FREES);
    fitRow(r.el, { steps: STEPS, fits: r.fits });
    expect(r.at()).toBeNull();
  });

  it('gives way no further than the first step that fits', () => {
    const a = row(440, 400, FREES);
    fitRow(a.el, { steps: STEPS, fits: a.fits });
    expect(a.at()).toBe('snug');
    const b = row(500, 400, FREES);
    fitRow(b.el, { steps: STEPS, fits: b.fits });
    expect(b.at()).toBe('tight');
  });

  it('stops at its last step where nothing fits', () => {
    const r = row(900, 400, FREES);
    fitRow(r.el, { steps: STEPS, fits: r.fits });
    expect(r.at()).toBe('bare');
  });

  it('takes back what it gave up once there is room again', () => {
    let room = 300;
    const r = row(500, 0, FREES);
    const fits = () => 500 - ({ none: 0, snug: 50, tight: 130, bare: 250 }[r.at() ?? 'none'] ?? 0) <= room;
    fitRow(r.el, { steps: STEPS, fits });
    expect(r.at()).toBe('bare');
    room = 460;
    fitRow(r.el, { steps: STEPS, fits });
    expect(r.at()).toBe('snug');
    room = 600;
    fitRow(r.el, { steps: STEPS, fits });
    expect(r.at()).toBeNull();
  });

  it('is measured whole before it is judged', () => {
    const r = row(500, 400, FREES);
    const seen: (string | null)[] = [];
    fitRow(r.el, { steps: STEPS, fits: r.fits, whole: () => seen.push(r.at()) });
    expect(seen).toEqual([null]);
    expect(r.at()).toBe('tight');
  });
});
