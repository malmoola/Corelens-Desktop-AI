/** Fitting the page to what is on it, from wherever it is asked. */
import { activePage } from '../lib/pages';
import { isVisible, layersOf } from '../lib/layers';
import { pageAround } from '../lib/pageRect';
import { useStore } from '../state/store';
import { t } from '../i18n';

/**
 * Draws the open page closely round the devices of the views in sight. A
 * sheet of a set paper size lets go of that size, since it no longer has
 * it, and a page that was switched off is shown: there is nothing to see
 * of the fit otherwise. The caller then fits the view to it.
 */
export function fitPageToContent(): void {
  const s = useStore.getState();
  const { nodes, canvas } = activePage(s.doc);
  const layers = layersOf(canvas.layers);
  const shown = nodes.filter((n) => isVisible((n.data as { layers?: string[] }).layers, layers));
  s.setCanvas({
    sheetRect: pageAround(shown),
    sheet: true,
    ...(canvas.pageSize ? { pageSize: undefined, growPage: true } : {}),
  });
  s.setStatusMessage(t('canvasTools.pageFitted'));
}
