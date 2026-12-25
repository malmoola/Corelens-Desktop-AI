import { describe, expect, it } from 'vitest';

import { overviewFrame, overviewScale } from './CanvasMiniMap';

describe('the overview’s size', () => {
  it('is its own where the canvas has room', () => {
    expect(overviewScale(1200, 900)).toBe(1);
  });

  it('takes no more than a quarter of a narrow pane, or a little over a fifth of a short one', () => {
    for (const [w, h] of [[590, 380], [400, 700], [900, 300], [640, 420]] as const) {
      const s = overviewScale(w, h);
      expect(200 * s).toBeLessThanOrEqual(w * 0.25 + 1);
      expect(150 * s).toBeLessThanOrEqual(h * 0.22 + 1);
    }
  });

  it('never shrinks below two fifths, and a pane not yet measured leaves it whole', () => {
    expect(overviewScale(100, 100)).toBe(0.4);
    expect(overviewScale(0, 0)).toBe(1);
  });
});

describe('the overview’s frame', () => {
  it('holds the page and the window at the size it is drawn', () => {
    const page = { x: -3000, y: -2000, width: 12000, height: 9000 };
    const view = { x: 0, y: 0, width: 800, height: 600 };
    for (const [w, h] of [[200, 150], [118, 88]] as const) {
      const f = overviewFrame(page, view, w, h);
      expect(f.x).toBeLessThanOrEqual(page.x);
      expect(f.y).toBeLessThanOrEqual(page.y);
      expect(f.x + w * f.scale).toBeGreaterThanOrEqual(page.x + page.width);
      expect(f.y + h * f.scale).toBeGreaterThanOrEqual(page.y + page.height);
    }
  });
});
