/**
 * What the colours mean, when they mean something other than health.
 *
 * Colouring by subnet is only useful if you can tell which colour is which
 * subnet. Without a legend it is a pretty diagram that has stopped saying
 * anything — worse than the plain one it replaced.
 */
import { memo, useMemo } from 'react';

import { useStore } from '../state/store';
import { legendFor, type ColourBy } from '../lib/tinting';
import { activePage } from '../lib/pages';
import { drawnLegend } from '../lib/drawnLinks';
import { linkMarkColours } from '../theme';
import { t, type MessageKey } from '../i18n';
import { groundFor } from '../themes/blueprint-classic';

/** What the legend is headed with, per way of colouring. */
const WHAT = (by: ColourBy) => t(`colourBy.${by}` as MessageKey);

export const ColourLegend = memo(function ColourLegend() {
  const nodes = useStore((s) => activePage(s.doc).nodes);
  const edges = useStore((s) => activePage(s.doc).edges);
  const hideManagement = useStore((s) => activePage(s.doc).canvas.hideManagement);
  const colourBy = useStore((s) => activePage(s.doc).canvas.colourBy ?? 'health');
  const ground = useStore((s) => groundFor(s.settings.canvasTheme, s.settings.ground));
  const setCanvas = useStore((s) => s.setCanvas);

  const items = useMemo(
    () => legendFor(nodes, colourBy, ground),
    [nodes, colourBy, ground],
  );

  // What the link colours mean, once the devices have been asked about the
  // drawn links — only the ones on this page.
  const linkItems = useMemo(() => drawnLegend(edges), [edges]);
  const linkColours = linkMarkColours(ground);
  const links = linkItems.length > 0 && (
    <div className="cv-legend-links" data-region="link-legend" aria-label={t('drawn.legend')}>
      <div className="cv-legend-head">
        <span>{t('drawn.legend')}</span>
      </div>
      <div className="cv-legend-items">
        {linkItems.map((i) => (
          <span key={i.key} className="cv-legend-item">
            <i className="cv-legend-line" style={{ background: linkColours[i.key] }} />
            <span className="cv-legend-key">{t(`drawn.legend.${i.key}`)}</span>
            <span className="cv-legend-count">
              {i.count}
              {i.key === 'management' && hideManagement ? ` · ${t('drawn.legend.hidden')}` : ''}
            </span>
          </span>
        ))}
      </div>
    </div>
  );

  if (colourBy === 'health') return links ? <div className="cv-legend">{links}</div> : null;

  return (
    <div className="cv-legend" aria-label={t('colourLegend.label', { what: WHAT(colourBy) })} data-colour-by={colourBy}>
      <div className="cv-legend-head">
        <span>{WHAT(colourBy)}</span>
        <button
          type="button"
          className="cv-legend-off"
          title={t('colourLegend.goBackToColouring')}
          onClick={() => setCanvas({ colourBy: 'health' })}
        >
          ×
        </button>
      </div>
      {items.length === 0 ? (
        <p className="cv-help">{t(`colourBy.none.${colourBy}` as MessageKey)}</p>
      ) : (
        <div className="cv-legend-items">
          {items.slice(0, 24).map((i) => (
            <span key={i.key} className="cv-legend-item">
              <i style={{ background: i.colour }} />
              <span className="cv-legend-key">{i.key}</span>
              <span className="cv-legend-count">{i.count}</span>
            </span>
          ))}
          {items.length > 24 && (
            <span className="cv-help">{t('colourLegend.more', { count: items.length - 24 })}</span>
          )}
        </div>
      )}
      {links}
    </div>
  );
});
