/**
 * The view after a layout, in one place: the toolbar and the command
 * palette run the same layouts and must leave the window the same way.
 */
import { t } from '../i18n';
import { leftTheView, shownPart } from '../lib/arrangeView';
import { foldedAmong, withFolded } from '../lib/folds';
import { activePage } from '../lib/pages';
import { foldsNow, useStore, type TopoNode } from '../state/store';

interface View {
  x: number;
  y: number;
  zoom: number;
}

interface Flow {
  getViewport: () => View;
}

/** The views on either side of a layout, by the page's objects as they were
 *  before it: `view` is what was looked at then, and `left` where the layout
 *  took it, null until it has arrived. */
const looked = new WeakMap<readonly TopoNode[], { view: View; left: View | null }>();
const LANDS_MS = 60;
const LANDS_LOOKS = 50;

const sameView = (a: View, b: View) => Math.abs(a.x - b.x) < 1 && Math.abs(a.y - b.y) < 1 && Math.abs(a.zoom - b.zoom) < 1e-3;

/**
 * A layout undone, or done again: the view goes back with the devices, to
 * what was looked at before it (or to where it had taken it). The devices
 * used to go back alone, and stood as a thumbnail in a corner of the view the
 * layout was shown at. Not where the view was moved since: that is theirs.
 *
 * Told of every change of the page's objects; only a step taken back or again
 * brings the very list of them that a view is kept for.
 */
export function viewWithStep(was: readonly TopoNode[], now: readonly TopoNode[], flow: Flow & { setViewport: (v: View) => unknown }): void {
  const kept = looked.get(now);
  if (!kept || was === now) return;
  const here = flow.getViewport();
  if (kept.left && !sameView(here, kept.left)) return;
  looked.set(was, { view: here, left: kept.view });
  void flow.setViewport(kept.view);
}

/**
 * Brings the view to what a layout just placed, by `fit`: what the Fit
 * button does.
 *
 * A layout of the page is always shown whole, one that found everything
 * where it would put it (`already`) as well: the drawing asked for is on the
 * page, and may be a corner of the window. One of
 * a selection is shown only when some of it is no longer in the window,
 * and so is one that keeps the arrangement (`whenLeft`), which is read
 * from the devices that are selected, or from every device when fewer than
 * two are.
 */
export function viewToResult(
  r: { moved: number; scope?: 'selection' | 'page'; already?: boolean },
  nodes: readonly TopoNode[],
  flow: Flow,
  size: { width: number; height: number },
  toFit: () => void,
  whenLeft = false,
): void {
  const fit = () => {
    const past = useStore.getState().past;
    const pageId = useStore.getState().doc.activePageId;
    const before = r.moved > 0 ? past[past.length - 1]?.pages.find((p) => p.id === pageId)?.nodes : undefined;
    const kept = { view: { ...flow.getViewport() }, left: null as View | null };
    if (before) looked.set(before, kept);
    toFit();
    if (!before) return;
    // A fit asked for by way of the canvas comes when it has drawn the page.
    const landed = (looks: number) => {
      const here = { ...flow.getViewport() };
      if (sameView(here, kept.view) && looks > 0) setTimeout(() => landed(looks - 1), LANDS_MS);
      else kept.left = here;
    };
    setTimeout(() => landed(LANDS_LOOKS), LANDS_MS);
  };
  if (r.moved === 0 && !(r.already && r.scope !== 'selection' && !whenLeft)) return;
  if (r.scope !== 'selection' && !whenLeft) {
    fit();
    return;
  }
  const selected = nodes.filter((n) => n.selected && n.type === 'device');
  const chosen = selected.length >= 2 ? selected : nodes.filter((n) => n.type === 'device');
  const boxes = chosen.map((n) => ({
    x: n.position.x,
    y: n.position.y,
    width: n.width ?? n.measured?.width ?? 76,
    height: n.height ?? n.measured?.height ?? 76,
  }));
  if (leftTheView(boxes, shownPart(flow.getViewport(), size))) fit();
}

/** Lines up or spreads the selection, and says how much moved: the one way
 *  the menu, the keys and the toolbar do it. */
export function arrangeSelection(how: Parameters<ReturnType<typeof useStore.getState>['arrange']>[1]): void {
  const st = useStore.getState();
  const before = activePage(st.doc).nodes;
  const folds = foldsNow(st);
  const moved = st.arrange(before.filter((n) => n.selected).map((n) => n.id), how);
  if (moved === 0) {
    st.sayOfDiagram(t('canvasTools.alreadyArranged'));
    return;
  }
  const was = new Map(before.map((n) => [n.id, n]));
  const away = foldedAmong(activePage(useStore.getState().doc).nodes.filter((n) => was.get(n.id) !== n).map((n) => n.id), folds);
  st.sayOfDiagram(t('fold.moved', { what: withFolded(t('plural.object', { count: moved }), away) }));
}
