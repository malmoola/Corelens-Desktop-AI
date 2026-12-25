/**
 * The guided tour beside the canvas. Shown only on a project that
 * carries one — the guided sample, or a project made by Map a network —
 * and hidden for good with one click. It reads what the person has done;
 * it never starts anything.
 */
import { memo, useEffect, useRef, useState } from 'react';
import { useReactFlow, useStore as useFlowStore, useStoreApi } from '@xyflow/react';

import { boxesWithNames, clearView, type Box } from '../lib/clearView';
import type { View } from '../lib/farView';
import { fitOf, showFit } from '../lib/fittedView';
import { activePage } from '../lib/pages';
import { classicRunning, crawlForm, crawlResult, crawlReview } from '../lib/crawlRun';
import { guideProgress, newlyDone } from '../lib/guide';
import { useKept } from '../lib/keptState';
import { useRuntimeSlowly, useStore } from '../state/store';
import { anyDeviceDrawn, deviceSelected, linkSelected } from '../state/chromeSelectors';
import { t } from '../i18n';
import { ChromeIcon } from './chromeIcons';

export const GuidePanel = memo(function GuidePanel() {
  // Most projects carry no tour, and one hidden stays hidden. What follows
  // the checks four times a second and reads Discover's form is mounted only
  // while there is a tour to show.
  const shown = useStore((s) => Boolean(s.doc.guide && !s.doc.guide.hidden));
  // This is mounted with the canvas, as a project opens. A tour put away or
  // asked for later is shown over the view the person has.
  const [asOpened, setAsOpened] = useState(shown);
  if (asOpened && !shown) setAsOpened(false);
  return shown ? <Tour asOpened={asOpened} /> : null;
});

/** How long a view asked for has to be made before it is looked at, and
 *  between the looks that tell when it has come to rest. */
const VIEW_MADE_MS = 100;

/** Moves the view, where it has to, so that nothing drawn is under the card. */
function makeRoom(el: HTMLElement, rf: ReturnType<typeof useReactFlow>, flow: ReturnType<typeof useStoreApi>): void {
  const canvas = el.closest('.cv-canvas');
  if (!canvas) return;
  const placeOf = (f: Element | null): Box[] => {
    const pane = (canvas.querySelector('.react-flow') ?? canvas).getBoundingClientRect();
    const r = f?.getBoundingClientRect();
    return r && r.width > 0 ? [{ x: r.left - pane.left, y: r.top - pane.top, w: r.width, h: r.height }] : [];
  };
  const beside = (from: View): View | null => {
    const tour = placeOf(el);
    const page = activePage(useStore.getState().doc);
    const { width, height } = flow.getState();
    const boxes = boxesWithNames(page.nodes, page.edges, page.canvas.nodeStyle);
    const clearOf = (furniture: Box[]) => clearView(boxes, { width, height }, furniture, from);
    // The overview lies over every page that opens; it is kept clear of only
    // where the page moves for the card, and has room for both.
    const forCard = clearOf(tour);
    return forCard && (clearOf([...tour, ...placeOf(canvas.querySelector('.cv-minimap'))]) ?? forCard);
  };
  const now = rf.getViewport();
  const fitted = fitOf(now);
  // Beside the card again when the canvas changes size, for as long as the
  // card is there.
  if (fitted) {
    showFit(rf, () => {
      const from = fitted();
      return from && (beside(from) ?? from);
    });
    return;
  }
  const view = beside(now);
  if (view) void rf.setViewport(view);
}

/**
 * Gives the card a place beside the drawing, once, as a project with the
 * sample's tour opens: the view a page opens at is fitted to the whole
 * canvas, and the card lay over the devices its steps name. Not for the
 * first-crawl tour, whose steps are in Discover: a network mapped with it
 * would open smaller every time until the tour is hidden. Only for what was
 * drawn when the project opened; a page being drawn on is not moved under
 * the hand, nor one somebody is at work on when the tour is shown again.
 *
 * And once more where the page was empty: what a first discovery draws on it
 * is shown whole, which is over the whole canvas again, and the devices the
 * tour has just led to were under the card that says so.
 */
function useRoomForCard(card: React.RefObject<HTMLElement | null>, asOpened: boolean): void {
  const rf = useReactFlow();
  const flow = useStoreApi();
  const [wanted] = useState(() => {
    const { doc } = useStore.getState();
    return asOpened && doc.guide?.kind !== 'crawl' && activePage(doc).nodes.length > 0;
  });
  // The page has the view it opens at.
  const opened = useFlowStore((s) => s.nodesInitialized && !s.fitViewQueued && s.panZoom !== null && s.width > 0 && s.height > 0);
  const done = useRef(!wanted);
  useEffect(() => {
    const el = card.current;
    if (done.current || !opened || !el) return;
    done.current = true;
    makeRoom(el, rf, flow);
  }, [opened, card, flow, rf]);

  const empty = useRef(activePage(useStore.getState().doc).nodes.length === 0);
  // The view a result asks for on the page: the whole of it, or what was added.
  const asked = useStore((s) => s.fitRequest + s.showRequest.seq);
  const seen = useRef(asked);
  useEffect(() => {
    if (asked === seen.current) return;
    seen.current = asked;
    if (!empty.current || activePage(useStore.getState().doc).nodes.length === 0) return;
    empty.current = false;
    let last = '';
    let timer: ReturnType<typeof setTimeout>;
    const look = () => {
      const el = card.current;
      const at = JSON.stringify(rf.getViewport());
      if (!el) return;
      // Still on its way there: the card is looked at once it has arrived.
      if (at !== last) {
        last = at;
        timer = setTimeout(look, VIEW_MADE_MS);
        return;
      }
      makeRoom(el, rf, flow);
    };
    timer = setTimeout(look, VIEW_MADE_MS);
    return () => clearTimeout(timer);
  }, [asked, card, flow, rf]);
}

function Tour({ asOpened }: { asOpened: boolean }) {
  const card = useRef<HTMLElement>(null);
  useRoomForCard(card, asOpened);
  const guide = useStore((s) => s.doc.guide);
  const selectedDevice = useStore(deviceSelected);
  const selectedLink = useStore(linkSelected);
  const sessionRunning = useStore((s) => s.session.state === 'running');
  // A step is ticked as its answer arrives, not a second later: the tour is
  // watched while it is followed.
  const runtime = useRuntimeSlowly(250);
  // What the first-crawl tour reads, from Discover's form and run.
  const [form] = useKept(crawlForm);
  const [classic] = useKept(classicRunning);
  const [found] = useKept(crawlResult);
  const [review] = useKept(crawlReview);
  const collecting = useStore((s) => s.discoverRun !== null);
  const devicesDrawn = useStore(anyDeviceDrawn);
  const kind = guide?.kind ?? 'sample';

  const state = {
    selectedDevice, selectedLink, sessionRunning, runtime,
    seedGiven: form.seed, loginGiven: form.login, crawlRunning: classic || collecting,
    crawlFound: found !== null, reviewPending: review !== null, devicesDrawn,
    done: guide?.done ?? [],
  };
  const fresh = guide ? newlyDone(state, kind) : [];
  useEffect(() => {
    if (fresh.length) useStore.getState().noteGuide(...fresh);
  }, [fresh.join(',')]); // eslint-disable-line react-hooks/exhaustive-deps

  if (!guide || guide.hidden) return null;
  const steps = guideProgress(state, kind);
  const next = steps.find((s) => !s.done);
  const count = steps.filter((s) => s.done).length;

  return (
    <aside ref={card} className="cv-tour" data-tour={kind} aria-label={t('tour.label')}>
      <header>
        <strong>{t('tour.label')}</strong>
        <span className="cv-help">{t('tour.progress', { done: count, total: steps.length })}</span>
        <button type="button" className="cv-btn cv-btn-small" onClick={() => useStore.getState().hideGuide()}>
          {t('tour.hide')}
        </button>
      </header>
      <ol>
        {steps.map(({ step, done }) => (
          <li key={step.id} className={done ? 'is-done' : next?.step.id === step.id ? 'is-next' : ''} aria-current={next?.step.id === step.id ? 'step' : undefined}>
            <span className="cv-tour-mark" aria-hidden="true">{done ? <ChromeIcon name="check" size={12} /> : '•'}</span>
            <span>
              <span className="cv-tour-title">{step.title}</span>
              {next?.step.id === step.id && <span className="cv-tour-detail">{step.detail}</span>}
            </span>
          </li>
        ))}
      </ol>
      {!next && <p className="cv-help">{kind === 'crawl' ? t('tour.crawl.finished') : t('tour.finished')}</p>}
    </aside>
  );
}
