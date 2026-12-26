/**
 * The diagram's legend: what the colours mean.
 *
 * Colouring by subnet is only useful if you can tell which colour is which
 * subnet. Without a legend it is a pretty diagram that has stopped saying
 * anything — worse than the plain one it replaced.
 *
 * Under the device colours, what the links are drawn as: in the standard
 * theme what their ports were found to be made of, in Blueprint Classic
 * their roles. Only what the page's links have, with how many
 * (`diagramLegend`), so it never explains a line the drawing does not
 * draw. The page can hide it (`legendHidden`), and an export follows.
 */
import { memo, useMemo, useSyncExternalStore } from 'react';

import { useStore, type TopoEdge, type TopoNode } from '../state/store';
import { useCrumbRoom } from '../state/crumbRoom';
import { pageEdgesAsDrawn, pageNodesAsDrawn } from '../state/chromeSelectors';
import { legendFor, type ColourBy } from '../lib/tinting';
import { activePage } from '../lib/pages';
import { diagramLegend, legendLabel, type LegendEntry } from '../lib/diagramLegend';
import { linkMarkColours } from '../theme';
import type { DeviceType } from '../types/domain';
import { DEVICE_LABEL } from './icons';
import { crowdedLinks, subscribeChips } from './edges/chipRegistry';
import { t, type MessageKey } from '../i18n';
import { BLUEPRINT_THEME, colouringFor, groundFor } from '../themes/blueprint-classic';
import { BlueprintSwatch } from '../themes/blueprint-classic/BlueprintPanels';

/** A kind of device by the name the shapes panel gives it. */
const kindName = (key: string) => DEVICE_LABEL[key as DeviceType] ?? key;

/** What the legend is headed with, per way of colouring. */
const WHAT = (by: ColourBy) => t(`colourBy.${by}` as MessageKey);

const none = () => 0;

export const ColourLegend = memo(function ColourLegend() {
  // What each device and link is, not where it stands or whether it is
  // selected: the legend counts kinds, and was worked out and drawn again
  // for every click and every device let go.
  const nodes = useStore(pageNodesAsDrawn) as TopoNode[];
  const edges = useStore(pageEdgesAsDrawn) as TopoEdge[];
  const hideManagement = useStore((s) => activePage(s.doc).canvas.hideManagement);
  const hideLogical = useStore((s) => activePage(s.doc).canvas.hideLogical);
  const hidden = useStore((s) => activePage(s.doc).canvas.legendHidden === true);
  const colourBy = useStore((s) => colouringFor(s.settings.canvasTheme, activePage(s.doc).canvas.colourBy));
  const theme = useStore((s) => s.settings.canvasTheme);
  const ground = useStore((s) => groundFor(s.settings.canvasTheme, s.settings.ground));
  const setCanvas = useStore((s) => s.setCanvas);
  const blueprint = theme === BLUEPRINT_THEME;
  // Blueprint Classic lists the links that are down, so it follows their
  // health; the standard theme's entries do not depend on it.
  const health = useStore((s) => (blueprint ? s.runtime : null));
  const session = useStore((s) => (blueprint ? s.session : null));

  const items = useMemo(
    () => legendFor(nodes, colourBy, ground, colourBy === 'role' ? kindName : undefined),
    [nodes, colourBy, ground],
  );

  const linkItems = useMemo(
    () => diagramLegend(nodes, edges, {
      theme,
      hideManagement,
      hideLogical,
      linkStatus: health || session ? useStore.getState().linkStatus : undefined,
    }),
    [nodes, edges, theme, hideManagement, hideLogical, health, session],
  );
  // The breadcrumb stands in the same corner: the legend starts under it.
  const crumbs = useCrumbRoom((s) => s.height);
  const room = crumbs > 0 ? ({ '--crumbs-room': `${crumbs}px` } as React.CSSProperties) : undefined;
  // On paper a link cannot be pointed at: how many have no room for their
  // port labels is said with the key, or in its place.
  const onPaper = useStore((s) => s.printing && (s.doc.portLabels ?? 'always') === 'always');
  const left = useSyncExternalStore(subscribeChips, onPaper ? crowdedLinks : none);
  const note = left > 0 && <p className="cv-help" data-region="ports-left-out">{t('export.portsLeftOut', { count: left })}</p>;
  const alone = note ? <div className="cv-legend" data-region="legend">{note}</div> : null;
  if (hidden) return alone;

  const linkColours = linkMarkColours(ground);
  const swatch = (i: LegendEntry) =>
    i.kind === 'mark'
      ? <i className="cv-legend-line" style={{ background: linkColours[i.key] }} />
      : <BlueprintSwatch entry={i.key} />;
  const links = linkItems.length > 0 && (
    <div className="cv-legend-links" data-region="link-legend" aria-label={t('drawn.legend')}>
      <div className="cv-legend-head">
        <span>{t('drawn.legend')}</span>
      </div>
      <div className="cv-legend-items">
        {linkItems.map((i) => (
          <span key={i.key} className="cv-legend-item" data-entry={i.key}>
            {swatch(i)}
            <span className="cv-legend-key">{legendLabel(i)}</span>
            <span className="cv-legend-count">
              {i.count}
              {(i.key === 'management' && hideManagement) || (i.key === 'unmet' && hideLogical) ? ` · ${t('drawn.legend.hidden')}` : ''}
            </span>
          </span>
        ))}
      </div>
    </div>
  );

  if (colourBy === 'health') return links ? <div className="cv-legend" data-region="legend" style={room}>{links}{note}</div> : alone;

  return (
    <div className="cv-legend" data-region="legend" style={room} aria-label={t('colourLegend.label', { what: WHAT(colourBy) })} data-colour-by={colourBy}>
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
              <span className="cv-legend-key">{i.name}</span>
              <span className="cv-legend-count">{i.count}</span>
            </span>
          ))}
          {items.length > 24 && (
            <span className="cv-help">{t('colourLegend.more', { count: items.length - 24 })}</span>
          )}
        </div>
      )}
      {links}
      {note}
    </div>
  );
});
