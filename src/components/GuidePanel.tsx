/**
 * The guided tour beside the canvas. Shown only on a project that
 * carries one — the guided sample, or a project made by Map a network —
 * and hidden for good with one click. It reads what the person has done;
 * it never starts anything.
 */
import { memo, useEffect } from 'react';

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
  return shown ? <Tour /> : null;
});

function Tour() {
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
    <aside className="cv-tour" data-tour={kind} aria-label={t('tour.label')}>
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
