/**
 * What a re-crawl found that the diagram does not say.
 *
 * Discovery already merges into an existing diagram, which is right — nobody
 * wants a second copy of the network drawn beside the first. But merging
 * silently is only right when nothing moved. A switch that has disappeared, a
 * link that now lands on a different port, a device nobody expected: those are
 * findings, and folding them in without a word turns change detection back
 * into drawing.
 *
 * This reports, before anything is pressed. Drawing stays the operator's
 * decision. What it tells is the review's own comparison (`reconcile`), over
 * the whole crawl whatever rows are ticked, so the report and the review that
 * follows it cannot say different things of one crawl: a moved host, a pair
 * folded into one device and a device read in part are told here as the
 * review lists them. Four kinds of review item are no finding and are
 * counted in a line each: a device whose tables were read again with nothing
 * in them different, where a device says it is, offered as its rack,
 * another address the crawl would manage a device on, and a
 * line that says who manages a device, offered for removal once a cable
 * reaches it.
 */
import { useEffect, useMemo, useRef, useState } from 'react';
import { useReactFlow } from '@xyflow/react';

import type { Change } from '../lib/reconcile';
import type { CrawledDevice, Neighbor } from '../lib/ipc';
import { pageEdgesAsDrawn, pageNodesAsDrawn } from '../state/chromeSelectors';
import { useStore, type TopoEdge, type TopoNode } from '../state/store';
import { activePage } from '../lib/pages';
import { reviewKind, type ReviewKind } from '../lib/reviewGroups';
import type { LinkStyleDefaults } from '../lib/linkDefaults';
import { t } from '../i18n';
import { isDevice } from '../lib/deviceKind';

/** As much of a page as the comparison reads. */
export interface ComparedPage {
  nodes: TopoNode[];
  edges: TopoEdge[];
  canvas: { layers?: { id: string; name: string }[]; nodeStyle?: 'glyph' | 'card'; linkStyle?: Partial<LinkStyleDefaults> };
}

/** After the page last changed, how long before it is compared again: the
 *  comparison builds the crawl's whole topology, which is not for every
 *  keystroke in a label. */
const QUIET_MS = 250;

/**
 * The active page as the comparison reads it: who is drawn and what each
 * says, never where it sits. A device moved or selected hands back the lists
 * read before, so dragging compares nothing again.
 */
function useComparedPage(): ComparedPage {
  const nodes = useStore(pageNodesAsDrawn) as TopoNode[];
  const edges = useStore(pageEdgesAsDrawn) as TopoEdge[];
  const layers = useStore((s) => activePage(s.doc).canvas.layers);
  // What the crawl would add is stored at the size the page draws it, and
  // placed for the links as the page draws them.
  const nodeStyle = useStore((s) => activePage(s.doc).canvas.nodeStyle);
  const linkStyle = useStore((s) => activePage(s.doc).canvas.linkStyle);
  return useMemo(() => ({ nodes, edges, canvas: { layers, nodeStyle, linkStyle } }), [nodes, edges, layers, nodeStyle, linkStyle]);
}

type Shown = { nodeId?: string; edgeId?: string };

function Group({
  name,
  title,
  hint,
  items,
  onShow,
}: {
  name: string;
  title: string;
  hint: string;
  items: Change[];
  onShow: (item: Shown) => void;
}) {
  if (items.length === 0) return null;
  return (
    <div className="cv-change-group" data-group={name}>
      <h4>
        {title} <span className="cv-change-count">{items.length}</span>
      </h4>
      <p className="cv-help">{hint}</p>
      <ul>
        {items.map((c) => (
          <li key={c.id} data-only-told={c.reportOnly ? 'yes' : undefined}>
            {/* Findable, not just listed. "OLD-SW is gone" is only useful if
                you can see which box on the diagram that is — and a report
                that cannot be acted on is a report nobody reads twice. */}
            {c.at ? (
              <button type="button" className="cv-change-show cv-change-title" onClick={() => onShow(c.at!)}>
                {c.title}
              </button>
            ) : (
              <span className="cv-change-title">{c.title}</span>
            )}
            {c.details.length > 0 && <span className="cv-reconcile-detail"> {c.details.join(' · ')}</span>}
          </li>
        ))}
      </ul>
    </div>
  );
}

export function ChangeReport({
  result,
  changesFor,
  applied = false,
}: {
  /** The crawl the report is of. */
  result: { devices: CrawledDevice[]; notVisited: Neighbor[] };
  /** Changes of this crawl were applied to the diagram: with nothing left
   *  to tell, the report says the diagram matches the run, not that
   *  nothing changed. */
  applied?: boolean;
  /** The review's comparison of that crawl with a page, every row counted;
   *  null while there is nothing to compare. */
  changesFor: (page: ComparedPage) => Change[] | null;
}) {
  // The active page: a crawl merges into whatever page is open, and
  // "jump to it" needs the node to actually be part of the rendered page.
  const page = useComparedPage();
  const rf = useReactFlow();
  const select = useStore((s) => s.select);

  // Compared at once for a crawl not yet told, and after a pause when the
  // page or the form's choices change under one that is.
  const [told, setTold] = useState<{ result: unknown; changes: Change[] | null } | null>(null);
  const toldFor = useRef<unknown>(null);
  useEffect(() => {
    const id = window.setTimeout(
      () => {
        toldFor.current = result;
        setTold({ result, changes: changesFor(page) });
      },
      toldFor.current === result ? QUIET_MS : 0,
    );
    return () => window.clearTimeout(id);
  }, [result, changesFor, page]);

  /** Put the thing this line is about in front of the reader. */
  const show = ({ nodeId, edgeId }: Shown) => {
    if (edgeId) {
      select(null, edgeId);
      return;
    }
    if (!nodeId) return;
    // Where it sits now, which the page read for comparing does not follow.
    const node = activePage(useStore.getState().doc).nodes.find((n) => n.id === nodeId);
    if (!node) return;
    rf.setCenter(
      node.position.x + (node.width ?? node.measured?.width ?? 120) / 2,
      node.position.y + (node.height ?? node.measured?.height ?? 60) / 2,
      // The zoom is left alone: someone reading a list of changes has usually
      // set the view to see the shape of things.
      { duration: 320, zoom: rf.getZoom() },
    );
    select(nodeId, null);
  };

  // On an empty diagram everything is new, and saying so is noise: the whole
  // point of the first crawl is that none of it is there yet.
  const drawn = page.nodes.filter(isDevice).length;
  if (drawn === 0) return null;
  const changes = told && told.result === result ? told.changes : null;
  if (!changes) return null;

  const findings = changes.filter((c) => !c.aside);
  const reread = changes.filter((c) => c.aside === 'reread').length;
  const older = changes.filter((c) => c.aside === 'older' && c.subject === 'device').length;
  const located = changes.filter((c) => c.aside === 'location').length;
  const mainAddresses = changes.filter((c) => c.aside === 'mainAddress').length;
  const managedLines = changes.filter((c) => c.aside === 'managedLine').length;
  const ports = changes.filter((c) => c.aside === 'port').length;
  const judged = changes.filter((c) => c.aside === 'role').length;
  const asides = (
    <>
      {reread > 0 && <p className="cv-help" data-hint="change-reread">{t('changeReport.reread', { count: reread })}</p>}
      {older > 0 && <p className="cv-help" data-hint="change-older">{t('changeReport.older', { count: older })}</p>}
      {located > 0 && <p className="cv-help" data-hint="change-located">{t('changeReport.located', { count: located })}</p>}
      {ports > 0 && <p className="cv-help" data-hint="change-ports">{t('changeReport.ports', { count: ports })}</p>}
      {mainAddresses > 0 && <p className="cv-help" data-hint="change-main-addresses">{t('changeReport.mainAddresses', { count: mainAddresses })}</p>}
      {judged > 0 && <p className="cv-help" data-hint="change-judged">{t('changeReport.judged', { count: judged })}</p>}
      {managedLines > 0 && <p className="cv-help" data-hint="change-managed-lines">{t('changeReport.managedLines', { count: managedLines })}</p>}
    </>
  );

  if (findings.length === 0) {
    return (
      <div className="cv-change" data-state="same" data-applied={applied ? 'true' : undefined}>
        <h3>{t(applied ? 'changeReport.matchesNow' : 'changeReport.nothingHasChanged')}</h3>
        <p className="cv-help">
          {t(applied ? 'changeReport.matchesNowLine' : 'changeReport.everyDeviceAndLink')}
        </p>
        {asides}
      </div>
    );
  }

  const of = (kind: ReviewKind, subject: Change['subject']) => findings.filter((c) => reviewKind(c) === kind && c.subject === subject);
  const partCommon = findings.find((c) => c.partCommon)?.partCommon;
  return (
    <div className="cv-change" data-state="changed">
      <h3>{t('changeReport.whatChangedSinceThe')}</h3>
      <p className="cv-help">{t('changeReport.sameAsReview')}</p>
      <Group name="gone" title={t('changeReport.gone')} hint={t('changeReport.goneHint')} items={of('removed', 'device')} onShow={show} />
      <Group name="new" title={t('changeReport.new')} hint={t('changeReport.newHint')} items={of('added', 'device')} onShow={show} />
      <Group name="changed" title={t('changeReport.changed')} hint={t('changeReport.changedHint')} items={of('changed', 'device')} onShow={show} />
      <Group name="part" title={t('changeReport.part')} hint={[t('changeReport.partHint'), partCommon].filter(Boolean).join(' ')} items={of('part', 'device')} onShow={show} />
      <Group name="moved" title={t('changeReport.moved')} hint={t('changeReport.movedHint')} items={of('moved', 'device')} onShow={show} />
      <Group name="links-gone" title={t('changeReport.linksGone')} hint={t('changeReport.linksGoneHint')} items={of('removed', 'link')} onShow={show} />
      <Group name="links-changed" title={t('changeReport.linksChanged')} hint={t('changeReport.linksChangedHint')} items={of('changed', 'link')} onShow={show} />
      <Group name="links-new" title={t('changeReport.linksNew')} hint={t('changeReport.linksNewHint')} items={of('added', 'link')} onShow={show} />
      {asides}
    </div>
  );
}
