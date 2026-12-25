import { activePage } from '../lib/pages';
import { useStore } from '../state/store';
import type { DeviceNodeData } from '../types/domain';
import { t } from '../i18n';
import { useFilterCounts } from './useFilterCounts';

/** The line on the canvas while a filter or a focus is on: what is focused
 *  on, how many of the page's devices are left, and the way out. */
export function FilterPill() {
  const focus = useStore((s) => s.focus);
  const filter = useStore((s) => s.canvasFilter);
  const counts = useFilterCounts();
  const focused = useStore((s) =>
    s.focus?.ids.length === 1 ? (activePage(s.doc).nodes.find((n) => n.id === s.focus!.ids[0])?.data as DeviceNodeData | undefined)?.label : undefined);
  if (!focus && !counts) return null;
  const what = focus && focus.ids.length > 1 ? t('plural.device', { count: focus.ids.length }) : focused || t('canvas.linkEndDevice');
  return (
    <div className="cv-dim-chip" role="status">
      {focus ? t('filterPill.focused', { what, links: t('plural.link', { count: focus.hops }) }) : t('filterPill.filtered')}
      {counts && ` · ${t(counts.hiding ? 'filterPill.shown' : 'filterPill.lit', { shown: counts.shown, devices: t('plural.device', { count: counts.total }) })}`}
      {focus && <button type="button" className="cv-btn cv-btn-small" onClick={() => useStore.getState().setFocus(null)}>{t('filterPill.leave')}</button>}
      {filter && <button type="button" className="cv-btn cv-btn-small" onClick={() => useStore.getState().setCanvasFilter(null)}>{t('filterPill.clear')}</button>}
    </div>
  );
}
