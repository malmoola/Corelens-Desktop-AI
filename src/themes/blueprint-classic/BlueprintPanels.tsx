/**
 * Blueprint Classic's two panels on the canvas: the legend for its link
 * colours, and the drawing's title block.
 *
 * The legend is built from `EDGE_ROLE_STYLE`, the same map the links are
 * stroked from, so the two cannot drift apart. The title block takes its
 * values from the project, and the export writes the same cells.
 */
import { memo } from 'react';
import { Panel } from '@xyflow/react';

import { useStore } from '../../state/store';
import { t, type MessageKey } from '../../i18n';
import { DOWN_STYLE, EDGE_ROLE_STYLE, LINK_ROLES, WAN_BOLT_PATH, bpVar, type LinkRole } from '../blueprint-classic';

function Swatch({ token, width, dash }: { token: Parameters<typeof bpVar>[0]; width: number; dash?: string }) {
  return (
    <svg width="28" height="8" aria-hidden>
      <line x1="1" y1="4" x2="27" y2="4" style={{ stroke: bpVar(token), strokeWidth: width, strokeDasharray: dash, strokeLinecap: 'square' }} />
    </svg>
  );
}

const ROLE_KEY: Record<LinkRole, MessageKey> = {
  fabric: 'blueprint.role.fabric',
  access: 'blueprint.role.access',
  untrust: 'blueprint.role.untrust',
  trust: 'blueprint.role.trust',
  boundary: 'blueprint.role.boundary',
};

export const BlueprintLegend = memo(function BlueprintLegend() {
  return (
    <Panel position="bottom-right" className="cv-bp-legend" data-region="bp-legend" aria-label={t('blueprint.legend')}>
      <div className="cv-bp-legend-head">{t('blueprint.legend')}</div>
      {LINK_ROLES.map((role) => (
        <div key={role} className="cv-bp-legend-row" data-role={role}>
          <Swatch token={EDGE_ROLE_STYLE[role].token} width={EDGE_ROLE_STYLE[role].width} dash={EDGE_ROLE_STYLE[role].dash} />
          <span>{t(ROLE_KEY[role])}</span>
        </div>
      ))}
      <div className="cv-bp-legend-row" data-role="wan">
        <svg width="28" height="14" viewBox="-14 -7 28 14" aria-hidden>
          <line x1="-13" y1="0" x2="13" y2="0" style={{ stroke: bpVar('linkFabric'), strokeWidth: 1 }} />
          <path d={WAN_BOLT_PATH} style={{ fill: bpVar('wanBolt'), stroke: bpVar('text'), strokeWidth: 1 }} />
        </svg>
        <span>{t('blueprint.wan')}</span>
      </div>
      <div className="cv-bp-legend-row" data-role="down">
        <Swatch token={DOWN_STYLE.token} width={1.5} dash={DOWN_STYLE.dash} />
        <span>{t('blueprint.down')}</span>
      </div>
    </Panel>
  );
});

/** The cells of the title block, as the canvas and the export both write
 *  them. Dates in the machine's own format. */
export function titleCells(meta: { customer: string; engineer: string; name: string; createdAt: number; updatedAt: number } | null, pageName: string, page: number, pages: number) {
  const date = (ms: number | undefined) => (ms ? new Date(ms).toLocaleDateString() : '');
  return {
    createdOn: date(meta?.createdAt),
    createdBy: meta?.engineer ?? '',
    lastModified: date(meta?.updatedAt),
    customer: meta?.customer ?? '',
    title: [meta?.name, pages > 1 ? pageName : ''].filter(Boolean).join(' · '),
    page: t('blueprint.pageOf', { page, pages }),
  };
}

export const BlueprintTitleBlock = memo(function BlueprintTitleBlock() {
  const meta = useStore((s) => s.meta);
  const pageName = useStore((s) => s.doc.pages.find((p) => p.id === s.doc.activePageId)?.name ?? '');
  const page = useStore((s) => Math.max(1, s.doc.pages.findIndex((p) => p.id === s.doc.activePageId) + 1));
  const pages = useStore((s) => s.doc.pages.length);
  const c = titleCells(meta, pageName, page, pages);
  return (
    <Panel position="bottom-center" className="cv-bp-title" data-region="bp-title-block" aria-label={t('blueprint.titleBlock')}>
      <dl><dt>{t('blueprint.createdOn')}</dt><dd>{c.createdOn}</dd></dl>
      <dl><dt>{t('blueprint.createdBy')}</dt><dd>{c.createdBy}</dd></dl>
      <dl><dt>{t('blueprint.lastModified')}</dt><dd>{c.lastModified}</dd></dl>
      <dl className="is-centred"><dt>{t('blueprint.customer')}</dt><dd>{c.customer}</dd></dl>
      <dl className="is-centred"><dt>{t('blueprint.drawingTitle')}</dt><dd>{c.title}</dd></dl>
      <dl><dt>{t('blueprint.page')}</dt><dd>{c.page}</dd></dl>
    </Panel>
  );
});
