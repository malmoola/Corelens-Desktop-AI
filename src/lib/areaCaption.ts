/**
 * Where an area of Blueprint Classic says its name: large and bold in its
 * bottom left corner, unless a device or a device's name is there, then in
 * the next corner that is clear, and over its top edge where none is. In
 * the one corner always, it was written across whatever stood at the area's
 * foot. The canvas and the exports ask the same question.
 */
import { textWidth } from './textWidth';

export type CaptionPlace = 'bottom-left' | 'bottom-right' | 'top-left' | 'top-right' | 'above';

export const CAPTION_SIZE = 14;
/** The caption's line, and how far it is set in from the area's edge. */
const LINE = 20;
const INSET = 10;

interface Box { x: number; y: number; w: number; h: number }

/** `taken` as `chipObstacles` gives them: each box by its middle. */
export function captionPlace(area: Box, title: string, taken: readonly Box[]): CaptionPlace {
  const w = Math.min(area.w - 2 * INSET, textWidth(title.toUpperCase(), CAPTION_SIZE, true));
  const left = area.x + INSET;
  const right = area.x + area.w - INSET - w;
  const top = area.y + 3;
  const foot = area.y + area.h - 3 - LINE;
  const corners: [CaptionPlace, number, number][] = [
    ['bottom-left', left, foot], ['bottom-right', right, foot], ['top-left', left, top], ['top-right', right, top],
  ];
  const clear = (x: number, y: number) =>
    !taken.some((b) => b.x - b.w / 2 < x + w && b.x + b.w / 2 > x && b.y - b.h / 2 < y + LINE && b.y + b.h / 2 > y);
  return corners.find(([, x, y]) => clear(x, y))?.[0] ?? 'above';
}
