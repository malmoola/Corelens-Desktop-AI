import { describe, expect, it } from 'vitest';

import { CHAT_MIN, MARGIN, clampButton, clampSize, isDrag, nudgeSize, readPoint, readSize, resizeFrom } from './aiChatFrame';

const view = { w: 1400, h: 900 };

describe('the chat window grows and shrinks', () => {
  it('a drag on the left edge widens it, since it is held to the right', () => {
    expect(resizeFrom({ w: 512, h: 640 }, 'left', -200, 50, view)).toEqual({ w: 712, h: 640 });
  });

  it('a drag on the top edge makes it taller, and the corner does both', () => {
    expect(resizeFrom({ w: 512, h: 640 }, 'top', 40, -100, view)).toEqual({ w: 512, h: 740 });
    expect(resizeFrom({ w: 512, h: 640 }, 'corner', -88, -60, view)).toEqual({ w: 600, h: 700 });
  });

  it('never smaller than it can be used, never past the window', () => {
    expect(resizeFrom({ w: 512, h: 640 }, 'corner', 5000, 5000, view)).toEqual(CHAT_MIN);
    expect(resizeFrom({ w: 512, h: 640 }, 'corner', -5000, -5000, view)).toEqual({ w: view.w - 2 * MARGIN, h: view.h - 2 * MARGIN });
  });

  it('a size kept from a larger screen is fitted to this one', () => {
    expect(clampSize({ w: 2400, h: 1600 }, { w: 1024, h: 700 })).toEqual({ w: 1024 - 2 * MARGIN, h: 700 - 2 * MARGIN });
  });

  it('the arrow keys resize it from the keyboard, the way the corner does', () => {
    const s = { w: 512, h: 640 };
    expect(nudgeSize(s, 'ArrowLeft', view)).toEqual({ w: 536, h: 640 });
    expect(nudgeSize(s, 'ArrowRight', view)).toEqual({ w: 488, h: 640 });
    expect(nudgeSize(s, 'ArrowUp', view)).toEqual({ w: 512, h: 664 });
    expect(nudgeSize(s, 'ArrowDown', view)).toEqual({ w: 512, h: 616 });
    expect(nudgeSize(s, 'Enter', view)).toBeNull();
  });

  it('a kept size is read back, and anything else is no size', () => {
    expect(readSize('{"w":700,"h":500}')).toEqual({ w: 700, h: 500 });
    for (const bad of [null, '', 'nonsense', '{"w":"700","h":500}', '{"w":-5,"h":500}', '[1,2]', '{"w":1e400,"h":5}']) expect(readSize(bad)).toBeNull();
  });
});

describe('the Ask AI button goes where it is put', () => {
  const button = { w: 110, h: 40 };

  it('stays where it was dropped inside the window', () => {
    expect(clampButton({ x: 300, y: 200 }, button, view)).toEqual({ x: 300, y: 200 });
  });

  it('is brought back inside a window that shrank, or past any edge', () => {
    expect(clampButton({ x: 1300, y: 860 }, button, { w: 800, h: 600 })).toEqual({ x: 800 - 110 - MARGIN / 2, y: 600 - 40 - MARGIN / 2 });
    expect(clampButton({ x: -50, y: -9 }, button, view)).toEqual({ x: MARGIN / 2, y: MARGIN / 2 });
  });

  it('a press that hardly moves is a click, not a drag', () => {
    expect(isDrag(2, -3)).toBe(false);
    expect(isDrag(6, 0)).toBe(true);
    expect(isDrag(-3, -4)).toBe(true);
  });

  it('a kept place is read back, and anything else is the corner it starts in', () => {
    expect(readPoint('{"x":40,"y":60}')).toEqual({ x: 40, y: 60 });
    for (const bad of [null, '', '{', '{"x":40}', '{"x":"40","y":1}', 'null']) expect(readPoint(bad)).toBeNull();
  });
});
