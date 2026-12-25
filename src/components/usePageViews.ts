/**
 * Each page's own view while the project is open, and the view as the
 * canvas changes size (lib/fittedView.ts says what becomes of it).
 *
 * Both are done as they happen and not in an effect after: the page turned
 * to is drawn once, at its own view, and a canvas that changed size is
 * painted with the view for its size. On a page of a thousand devices a
 * frame at the wrong view is seen, and costs as much as the right one.
 */
import { useReactFlow, useStoreApi } from '@xyflow/react';
import { useCallback, useEffect, useRef } from 'react';

import type { View } from '../lib/farView';
import { anyInSight, fitOf, fittedBy, keepMiddle, sameView, showFit, type Fit, type Size } from '../lib/fittedView';
import { drawnBoxes } from '../lib/openingView';
import { activePage } from '../lib/pages';
import { useStore } from '../state/store';

/** A view as a page was left at it. `fit`: nobody had moved it since.
 *  `due`: with nothing on the page yet, what arrives on it by itself was
 *  still to be brought into view. */
interface Left {
  view: View;
  size: Size;
  fit: Fit | null;
  due: boolean;
}

/** Where a page with nothing on it stands: life size, at its corner. */
const EMPTY: View = { x: 0, y: 0, zoom: 1 };
/** How soon a view that is being moved is asked about again. */
const AGAIN_MS = 60;

/**
 * `dueRef`: the page in front has yet to be given the view it opens at, and
 * `open` gives it that, or leaves it due where nothing is on the page.
 * `heldRef`: a button is down on the canvas.
 */
export function usePageViews(dueRef: React.MutableRefObject<boolean>, open: () => void, heldRef: React.RefObject<unknown>): void {
  const rf = useReactFlow();
  const flow = useStoreApi();
  const left = useRef(new Map<string, Left>());
  /** The canvas's size the view now shown was made for. */
  const madeFor = useRef<Size | null>(null);
  /** The view last set here. */
  const mine = useRef<View | null>(null);

  const sizeNow = useCallback((): Size | null => {
    const { width, height, domNode } = flow.getState();
    // Hidden, the canvas has no size of its own.
    return width > 0 && height > 0 && domNode && domNode.clientWidth > 0 ? { width, height } : null;
  }, [flow]);

  const leave = useCallback((pageId: string) => {
    const view = rf.getViewport();
    if (madeFor.current) left.current.set(pageId, { view, size: madeFor.current, fit: fitOf(view), due: dueRef.current });
  }, [rf, dueRef]);

  /** A view as it was, on the canvas as it is now. */
  const show = useCallback((was: Left, size: Size) => {
    if (was.size.width === size.width && was.size.height === size.height) {
      if (was.fit) fittedBy(was.fit, was.view);
      void rf.setViewport(was.view);
      mine.current = was.view;
      return;
    }
    const again = was.fit ? showFit(rf, was.fit) : null;
    mine.current = again ?? keepMiddle(was.view, was.size, size);
    if (!again) void rf.setViewport(mine.current);
  }, [rf]);

  /** The page in front as it was left, or at the view it opens at: never
   *  seen, or with all it holds out of sight. */
  const come = useCallback(() => {
    const page = activePage(useStore.getState().doc);
    const size = sizeNow() ?? madeFor.current;
    if (!size) return;
    madeFor.current = size;
    const was = left.current.get(page.id);
    if (was && (!was.due || page.nodes.length === 0)) {
      dueRef.current = was.due;
      show(was, size);
      if (page.nodes.length === 0 || anyInSight(drawnBoxes(page.nodes, page.edges, page.canvas.nodeStyle), rf.getViewport(), size)) return;
    }
    // What is pasted or drawn on a page with nothing on it stays under the
    // hand that put it there: the view of one turned to is not due.
    dueRef.current = page.nodes.length > 0;
    if (dueRef.current) open();
    else void rf.setViewport(EMPTY);
  }, [rf, sizeNow, show, dueRef, open]);

  const again = useRef(0);
  /** The view for the size the canvas has come to. */
  const settle = useCallback(function toSize() {
    window.clearTimeout(again.current);
    const st = useStore.getState();
    // A presentation fits its pages itself, and a print has a view of its own.
    if (st.presenting || st.printing) return;
    const size = sizeNow();
    if (!size) return;
    const from = madeFor.current;
    if (!from || dueRef.current) {
      madeFor.current = size;
      return;
    }
    if (from.width === size.width && from.height === size.height) return;
    const now = rf.getViewport();
    // Not from under a hand that has hold of the canvas, nor in the middle
    // of a glide: once it is let go of, or has landed.
    const el = flow.getState().domNode;
    const moving = el?.hasAttribute('data-moving') || el?.hasAttribute('data-hand') || (el?.hasAttribute('data-gliding') && !(mine.current && sameView(mine.current, now)));
    if (heldRef.current || moving) {
      again.current = window.setTimeout(toSize, AGAIN_MS);
      return;
    }
    madeFor.current = size;
    show({ view: now, size: from, fit: fitOf(now), due: false }, size);
  }, [rf, flow, sizeNow, show, dueRef, heldRef]);

  useEffect(() => {
    const unSize = flow.subscribe((s, was) => {
      if (s.width !== was.width || s.height !== was.height) settle();
    });
    settle();
    return () => {
      unSize();
      window.clearTimeout(again.current);
    };
  }, [flow, settle]);

  useEffect(
    () =>
      useStore.subscribe((s, was) => {
        if (s.meta?.id !== was.meta?.id) left.current.clear();
        else if (s.doc.activePageId !== was.doc.activePageId && !s.presenting) leave(was.doc.activePageId);
        if (s.doc.activePageId !== was.doc.activePageId) come();
      }),
    [leave, come],
  );

  // A presentation turns the pages and fits each; when it ends, the page in
  // front is as it was before, or as it opens where it was not seen then.
  const presenting = useStore((s) => s.presenting);
  useEffect(() => {
    if (!presenting) return;
    leave(useStore.getState().doc.activePageId);
    return come;
  }, [presenting, leave, come]);
  const printing = useStore((s) => s.printing);
  useEffect(() => {
    if (!printing) settle();
  }, [printing, settle]);
}
