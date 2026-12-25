import { useMemo } from 'react';

import { filterActive } from '../lib/canvasFilter';
import { activePage } from '../lib/pages';
import { useStore } from '../state/store';
import type { DeviceNodeData, DeviceType } from '../types/domain';
import { DEVICE_LABEL } from './icons';
import { t } from '../i18n';
import { ChromeIcon } from './chromeIcons';
import { useFilterCounts } from './useFilterCounts';

/**
 * Filter the drawing by what a device is, from the canvas itself.
 *
 * The full filter has done types all along, but behind a disclosure, beside
 * eight other criteria. What kind of device is the question asked most, so
 * it has a control of its own beside the pen.
 *
 * **It writes the same `canvasFilter` the dropdown does**, so the two are one
 * filter seen from two places rather than two filters to keep in step. Picking
 * a type here also turns hiding on: "only the switches" is not answered by
 * fading the rest. Where the other menu has them faded, this one says faded.
 *
 * Only the kinds actually on the page are offered, each with its count.
 * Offering an empty category is offering to show nothing.
 */
export function CanvasTypeFilter() {
  const nodes = useStore((s) => activePage(s.doc).nodes);
  const stored = useStore((s) => s.canvasFilter);
  const filter = useMemo(() => stored ?? {}, [stored]);
  const setFilter = useStore((s) => s.setCanvasFilter);
  const left = useFilterCounts();

  const counts = useMemo(() => {
    const by = new Map<string, number>();
    for (const n of nodes) {
      if (n.type !== 'device') continue;
      const t = (n.data as DeviceNodeData).deviceType;
      // A section is the backdrop the rest stands on, not a kind of device.
      if (!t || t === 'zone') continue;
      by.set(t, (by.get(t) ?? 0) + 1);
    }
    return [...by.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  }, [nodes]);

  if (counts.length === 0) return null;

  const chosen = filter.types ?? [];
  /** Nothing chosen is not "hide everything" — it is no filter at all, and
   *  the other criteria the dropdown may have set are left alone. */
  const showEveryKind = () => {
    const rest = { ...filter };
    delete rest.types;
    delete rest.hide;
    setFilter(filterActive(rest) ? rest : null);
  };

  const toggle = (t: string) => {
    const next = chosen.includes(t) ? chosen.filter((x) => x !== t) : [...chosen, t];
    if (next.length === 0) {
      showEveryKind();
      return;
    }
    setFilter({ ...filter, types: next, hide: true });
  };

  // What has become of the rest: off the page, or on it and faint.
  const state = chosen.length > 0 && left ? t(left.hiding ? 'canvasTypeFilter.hidden' : 'canvasTypeFilter.dimmed', { count: left.total - left.shown }) : null;

  return (
    <details className="cv-dropdown cv-type-filter">
      <summary
        className={`cv-icon-btn${chosen.length > 0 ? ' is-on' : ''}`}
        aria-label={state ? t('canvasTypeFilter.byTypeState', { state }) : t('canvasTypeFilter.byType')}
        title={t('canvasTypeFilter.showOnlyTheKinds')}
      >
        <ChromeIcon name="types" /><span className="cv-icon-word">{state ?? 'Types'}</span>
      </summary>
      <div className="cv-dropdown-menu cv-type-filter-menu">
        {counts.map(([t, count]) => (
          <label key={t} className="cv-check">
            <input type="checkbox" checked={chosen.includes(t)} onChange={() => toggle(t)} />
            {DEVICE_LABEL[t as DeviceType] ?? t} <span className="cv-type-count">{count}</span>
          </label>
        ))}
        <button
          type="button"
          className="cv-btn cv-btn-small"
          disabled={chosen.length === 0}
          onClick={showEveryKind}
        >
          {t('canvasTypeFilter.showEveryKind')}
        </button>
        <p className="cv-help">{t('canvasTypeFilter.nothingIsDeletedThis')}</p>
      </div>
    </details>
  );
}
