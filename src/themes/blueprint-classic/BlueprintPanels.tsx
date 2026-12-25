/**
 * Blueprint Classic on the canvas: the swatches its legend draws for link
 * roles, and the drawing's title block.
 *
 * A swatch is drawn from `EDGE_ROLE_STYLE`, the same map the links are
 * stroked from, so the two cannot drift apart. Which roles the legend lists
 * is the diagram's own (`diagramLegend`): only those its links have. The
 * title block takes its values from the project, and the export writes the
 * same cells.
 */
import { memo, useLayoutEffect, useRef, useState, type CSSProperties } from 'react';
import { Panel } from '@xyflow/react';

import { useOverviewSize } from '../../components/CanvasMiniMap';
import { useCrumbRoom } from '../../state/crumbRoom';
import { useStore } from '../../state/store';
import { setFitFoot } from '../../lib/fitRoom';
import { t } from '../../i18n';
import { formatDay, type TimeFormat } from '../../lib/timeFormat';
import { DOWN_STYLE, EDGE_ROLE_STYLE, WAN_BOLT_PATH, bpVar, type LinkRole } from '../blueprint-classic';

function Swatch({ token, width, dash }: { token: Parameters<typeof bpVar>[0]; width: number; dash?: string }) {
  return (
    <svg className="cv-bp-swatch" width="28" height="8" aria-hidden>
      <line x1="1" y1="4" x2="27" y2="4" style={{ stroke: bpVar(token), strokeWidth: width, strokeDasharray: dash, strokeLinecap: 'square' }} />
    </svg>
  );
}

/** The line a legend entry stands for, as the theme strokes it. */
export function BlueprintSwatch({ entry }: { entry: LinkRole | 'wan' | 'down' }) {
  if (entry === 'wan') {
    return (
      <svg className="cv-bp-swatch" width="28" height="14" viewBox="-14 -7 28 14" aria-hidden>
        <line x1="-13" y1="0" x2="13" y2="0" style={{ stroke: bpVar('linkFabric'), strokeWidth: 1 }} />
        <path d={WAN_BOLT_PATH} style={{ fill: bpVar('wanBolt'), stroke: bpVar('text'), strokeWidth: 1 }} />
      </svg>
    );
  }
  if (entry === 'down') return <Swatch token={DOWN_STYLE.token} width={1.5} dash={DOWN_STYLE.dash} />;
  const style = EDGE_ROLE_STYLE[entry];
  return <Swatch token={style.token} width={style.width} dash={style.dash} />;
}

/** The cells of the title block, as the canvas and the export both write
 *  them. Dates the way the Times setting writes a day. */
export function titleCells(meta: { customer: string; engineer: string; name: string; createdAt: number; updatedAt: number } | null, pageName: string, page: number, pages: number, timeFormat: TimeFormat) {
  const date = (ms: number | undefined) => (ms ? formatDay(ms, timeFormat) : '');
  return {
    createdOn: date(meta?.createdAt),
    createdBy: meta?.engineer ?? '',
    lastModified: date(meta?.updatedAt),
    customer: meta?.customer ?? '',
    title: [meta?.name, pages > 1 ? pageName : ''].filter(Boolean).join(' · '),
    page: t('blueprint.pageOf', { page, pages }),
  };
}

/** The least of its column the legend is left, in rem: its heading and a
 *  line or two under it. Where the title block would leave it less, the
 *  block is the one that is not drawn. */
const LEGEND_LEAST_REM = 4.5;

export const BlueprintTitleBlock = memo(function BlueprintTitleBlock() {
  const meta = useStore((s) => s.meta);
  const pageName = useStore((s) => s.doc.pages.find((p) => p.id === s.doc.activePageId)?.name ?? '');
  const page = useStore((s) => Math.max(1, s.doc.pages.findIndex((p) => p.id === s.doc.activePageId) + 1));
  const pages = useStore((s) => s.doc.pages.length);
  const timeFormat = useStore((s) => s.settings.timeFormat);
  const c = titleCells(meta, pageName, page, pages, timeFormat);
  // Along the bottom from the left corner, up to the overview in the right
  // one and never under it: the room left is the pane less the left ruler
  // where the page shows one, the overview, its frame and the gaps either
  // side of both.
  const overview = useStore((s) => s.settings.minimap);
  const size = useOverviewSize();
  const room = { '--bp-title-room': overview ? `calc(100% - var(--canvas-inset) - ${size.width + 2}px - 3 * var(--furniture-gap))` : 'calc(100% - var(--canvas-inset) - 2 * var(--furniture-gap))' } as CSSProperties;
  // The legend stands in the same corner column, from the top down. It is
  // told how much of the column this block takes, and ends above it: the
  // block is as tall as its cells make it, two rows of them on a narrow
  // canvas. A canvas too short for both, under a dock at a large interface
  // size, keeps the legend: the block is not drawn while it would leave the
  // legend less than its least, or, with no legend shown, while it would
  // reach the credit at the top of the same column.
  const block = useRef<HTMLDivElement>(null);
  const [crowded, setCrowded] = useState(false);
  const crumbs = useCrumbRoom((s) => s.height);
  useLayoutEffect(() => {
    const el = block.current;
    const canvas = el?.closest<HTMLElement>('.cv-canvas');
    // The pane the block is anchored to the bottom of.
    const pane = (el?.offsetParent ?? el?.parentElement) as HTMLElement | null;
    if (!el || !canvas || !pane) return;
    const say = () => {
      const gap = parseFloat(getComputedStyle(el).marginBottom) || 0;
      const rem = parseFloat(getComputedStyle(document.documentElement).fontSize) || 13;
      const top = pane.clientHeight - gap - el.offsetHeight;
      const legend = canvas.querySelector<HTMLElement>(':scope > .cv-legend');
      const credit = pane.querySelector<HTMLElement>('.react-flow__attribution');
      const above = legend && legend.offsetParent
        ? legend.offsetTop + LEGEND_LEAST_REM * rem + gap
        : credit ? credit.offsetTop + credit.offsetHeight + gap : 0;
      const out = top < above;
      setCrowded(out);
      // And a fitted view leaves the block its foot of the canvas.
      setFitFoot(out ? 0 : el.offsetHeight + gap * 2);
      if (out) canvas.style.removeProperty('--below-legend');
      else canvas.style.setProperty('--below-legend', `calc(${el.offsetHeight}px + var(--furniture-gap))`);
    };
    say();
    const sized = new ResizeObserver(say);
    sized.observe(el);
    sized.observe(pane);
    // The legend and the rulers come and go as the canvas's own children.
    const listed = new MutationObserver(say);
    listed.observe(canvas, { childList: true });
    return () => {
      sized.disconnect();
      listed.disconnect();
      canvas.style.removeProperty('--below-legend');
      setFitFoot(0);
    };
    // The legend starts lower while the breadcrumb is over it.
  }, [crumbs]);
  return (
    <Panel ref={block} position="bottom-left" className="cv-bp-title" data-region="bp-title-block" data-crowded={crowded ? '' : undefined} aria-label={t('blueprint.titleBlock')} style={room}>
      <dl><dt>{t('blueprint.createdOn')}</dt><dd>{c.createdOn}</dd></dl>
      <dl><dt>{t('blueprint.createdBy')}</dt><dd>{c.createdBy}</dd></dl>
      <dl><dt>{t('blueprint.lastModified')}</dt><dd>{c.lastModified}</dd></dl>
      <dl className="is-centred"><dt>{t('blueprint.customer')}</dt><dd>{c.customer}</dd></dl>
      <dl className="is-centred"><dt>{t('blueprint.drawingTitle')}</dt><dd>{c.title}</dd></dl>
      <dl><dt>{t('blueprint.page')}</dt><dd>{c.page}</dd></dl>
    </Panel>
  );
});
