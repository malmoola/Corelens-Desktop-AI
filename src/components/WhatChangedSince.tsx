/**
 * "What changed since it last worked" for the run a panel acts on. The run
 * it is compared with is the newest earlier run the engineer marked as
 * working, chosen by the backend and named in the answer with its note;
 * with no such run it says so and compares nothing, never taking the run
 * before as the one that worked. Each fact is cited to the command on each
 * side. It reads what the runs already hold: no device is asked.
 *
 * "Ask AI about this" is held to what the run timeline's is held to: shown
 * only with the chat on, a provider ready and the person agreed, never for
 * a remote provider while local only is on (read when an answer is shown
 * and again when it is pressed). It writes the facts as a question in the
 * chat for the person to send, whole, so the chat's redaction reads every
 * word of it on the way out.
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import { t } from '../i18n';
import { chatReady } from '../lib/aiSettings';
import { ipc, type WhatChanged } from '../lib/ipc';
import { answerFacts, historyCiteLabel, whatChangedQuestion } from '../lib/whatChanged';
import { useStore } from '../state/store';

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));
/** How the backend's refusal begins when no run is marked as working. */
const NO_BASELINE = 'No run is marked as working';

export function WhatChangedSince({ projectId, runId }: { projectId: string; runId: string | null }) {
  const [answer, setAnswer] = useState<WhatChanged | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [aiReady, setAiReady] = useState(false);
  const readAi = useCallback(() => ipc.aiSettings().then(chatReady).catch(() => false), []);

  // An answer is about one run: another run in focus clears it, and an
  // answer that arrives after the focus moved is dropped.
  const current = useRef(runId);
  // eslint-disable-next-line react-hooks/refs -- latest-value ref, read only by listeners and callbacks after render
  current.current = runId;
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- local state follows a prop or store value and is reset when it changes
    setAnswer(null);
    setProblem(null);
  }, [projectId, runId]);

  const show = () => {
    if (!runId) return;
    const asked = runId;
    setBusy(true);
    setProblem(null);
    void readAi().then(setAiReady);
    void ipc
      .whatChanged(projectId, runId)
      .then((a) => setAnswer(current.current === asked && a.after.run === asked ? a : null))
      .catch((e: unknown) => {
        setAnswer(null);
        if (current.current !== asked) return;
        const m = message(e);
        setProblem(m.startsWith(NO_BASELINE) ? t('whatChanged.noBaseline') : m);
      })
      .finally(() => setBusy(false));
  };
  // Read again on the press: a setting changed since the button was drawn
  // takes it away and hands nothing over.
  const ask = (a: WhatChanged) => {
    void readAi().then((ready) => {
      setAiReady(ready);
      if (ready) useStore.getState().askAi(null, whatChangedQuestion(a));
    });
  };

  const facts = answer ? answerFacts(answer) : [];
  const changes = answer ? answer.groups.flatMap((g) => g.changes) : [];
  return (
    <div className="cv-what-changed" data-region="what-changed">
      <div className="cv-discover-form">
        <button type="button" className="cv-btn" data-action="what-changed" disabled={!runId || busy} onClick={show}>{t('whatChanged.button')}</button>
        {answer && aiReady && <button type="button" className="cv-btn" data-action="what-changed-ask" onClick={() => ask(answer)}>{t('timeline.askAi')}</button>}
      </div>
      {problem && <p className="cv-help" data-hint="what-changed-problem">{problem}</p>}
      {answer && (
        <div data-region="what-changed-answer" data-before={answer.before.run} data-after={answer.after.run}>
          <p className="cv-help" data-hint="what-changed-against">
            {answer.before.chosen === 'knownGood' ? t('whatChanged.againstWorking', { after: answer.after.run, before: answer.before.run, started: answer.before.started }) : t('whatChanged.againstNamed', { after: answer.after.run, before: answer.before.run, started: answer.before.started })}
            {answer.before.note ? ` ${t('whatChanged.note', { note: answer.before.note })}` : ''}
          </p>
          <p className="cv-help" data-hint="what-changed-times">{t('whatChanged.times', { before: answer.before.times, after: answer.after.times })} {t('timeline.citedToCommand')}</p>
          {answer.notVisited.length > 0 && <p className="cv-help" data-hint="what-changed-notvisited">{t('timeline.notVisited', { devices: [...new Set(answer.notVisited.map((n) => n.device))].join(', ') })}</p>}
          {facts.length === 0 && changes.length === 0 ? (
            <p className="cv-help" data-hint="what-changed-none">{t('collect.diff.same')}</p>
          ) : (
            answer.groups.map((g) => (
              <div key={g.rank} data-group={g.rank}>
                <h5>{g.label}</h5>
                <ul className="cv-timeline-facts">
                  {g.facts.map((f, i) => (
                    <li key={`f${i}`} data-device={f.device} data-table={f.table} data-change={f.change}>
                      <b>{f.device}</b> {f.table} <span className="cv-mono">{f.key || '—'}</span> · {t(`timeline.fact.${f.change}`)}
                      {f.columns.map((c) => <span key={c.column} className="cv-mono"> {c.column}: {c.before || '—'} → {c.after || '—'}</span>)}
                      <div>
                        {(['before', 'after'] as const).flatMap((side) =>
                          f[side].map((c, j) => {
                            const l = historyCiteLabel(c, answer[side].times);
                            return <span key={`${side}${j}`} className="cv-timeline-cite" data-cite={side} title={l.title}>{t(`timeline.side.${side}`)}: {l.text}</span>;
                          }),
                        )}
                      </div>
                    </li>
                  ))}
                  {g.changes.map((c, i) => (
                    <li key={`c${i}`} data-change={c.change} data-kind={c.kind}>{c.subject}: {c.before || '—'} → {c.after || '—'}</li>
                  ))}
                </ul>
              </div>
            ))
          )}
          {answer.withheld.length > 0 && <p className="cv-help is-warning" data-hint="what-changed-withheld">{t('whatChanged.withheld', { parts: answer.withheld.join('; ') })}</p>}
          {answer.more && <p className="cv-help" data-hint="what-changed-more">{t('whatChanged.more', { shown: answer.shown, total: answer.total })}</p>}
        </div>
      )}
    </div>
  );
}
