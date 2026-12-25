/**
 * The room a fitted view leaves at the foot of the canvas, and at the head.
 *
 * Blueprint Classic draws its title block over the bottom of the canvas, as
 * a drawing has it along the foot of its sheet. A view fitted to the whole
 * canvas put the lowest row's names under it. The block says how much of the
 * foot it takes while it is drawn, and every fit of the page leaves it that
 * much; nothing is taken on a canvas without one.
 *
 * The breadcrumb that says what is folded away has the canvas's top left
 * corner, over whatever is there. It says how far down it reaches while it
 * is drawn. A fit of a page whose fans fold far out is mostly what folds
 * them, and the breadcrumb comes a moment after the view: the page says
 * whether it will.
 */
import type { FitViewOptions } from '@xyflow/react';

/** A fit's padding, as React Flow takes it. */
export type Padding = NonNullable<FitViewOptions['padding']>;

/** The names under the lowest devices, which a box round the devices does
 *  not hold, in screen pixels. */
const NAMES = 44;

let foot = 0;

/** How far down the breadcrumb reaches, with a little clear space under it:
 *  before it is drawn, on one row under the credit. */
const HEAD_CLEAR = 8;
const HEAD_EXPECTED = 56;

let head = 0;
let folds: () => boolean = () => false;

/** Says how far down the canvas the breadcrumb reaches; 0 for none. */
export function setFitHead(px: number): void {
  head = px;
}

/** Says how to tell whether a fit of the page folds fans, which draws one. */
export function setFitFolds(will: () => boolean): void {
  folds = will;
}

/** How many pixels of the canvas's head a fit leaves free. */
export const fitHead = (): number => (head > 0 ? head + HEAD_CLEAR : folds() ? HEAD_EXPECTED + HEAD_CLEAR : 0);

/** Says how many pixels of the canvas's foot are taken; 0 for none. */
export function setFitFoot(px: number): void {
  foot = px;
}

/** How many pixels of the canvas's foot are taken now. */
export const fitFoot = (): number => foot;

/** What the first fit of a page leaves at the foot when the block is on and
 *  not drawn yet to say how much it takes: its own height, and the names. */
const FIRST_FOOT = 110;

/** The padding of the fit a page opens at. `titled`: the title block is on. */
export function openingPadding(padding: number, height: number, titled: boolean): Padding {
  const plain = fitPadding(padding, height, true);
  if (!titled || foot > 0) return plain;
  return { ...(typeof plain === 'object' ? plain : { top: padding, left: padding, right: padding }), bottom: `${FIRST_FOOT}px` };
}

/** The padding of a fit: `padding` as a share of the canvas on every side,
 *  as React Flow has it, and at the foot and the head at least what is taken
 *  there.
 *  `names`: the box being fitted is round devices alone. */
export function fitPadding(padding: number, height: number, names = false): Padding {
  const taken = fitHead();
  if (foot === 0 && taken === 0) return padding;
  const plain = Math.floor((height - height / (1 + padding)) * 0.5);
  return {
    top: taken > plain ? `${Math.ceil(taken)}px` : padding,
    left: padding,
    right: padding,
    bottom: foot === 0 ? padding : `${Math.max(plain, Math.ceil(foot + (names ? NAMES : 0)))}px`,
  };
}
