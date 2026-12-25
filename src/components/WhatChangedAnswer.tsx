/**
 * "What changed since it last worked", as the backend answered it for the
 * run in focus on the run timeline, which is the one place it is asked. The
 * run it is compared with is the newest earlier run the engineer marked as
 * working, chosen by the backend and named here with its note, never the
 * run before taken as the one that worked. Each fact is cited to the
 * command on each side. An answer too long to show whole says how much of
 * it is shown and offers the two runs compared in full. `label` names a run
 * as the timeline does: by when it started.
 */
import { t } from '../i18n';
import type { WhatChanged } from '../lib/ipc';
import { columnName, factColumns, tableName } from '../lib/discoveryNames';
import { answerFacts, historyCiteLabel } from '../lib/whatChanged';

export function WhatChangedAnswer({ answer, label, onInFull }: { answer: WhatChanged; label: (runId: string) => string; onInFull?: () => void }) {
  const facts = answerFacts(answer);
  const changes = answer.groups.flatMap((g) => g.changes);
  const said = { after: label(answer.after.run), before: label(answer.before.run) };
  return (
    <div data-region="what-changed-answer" data-before={answer.before.run} data-after={answer.after.run}>
      <p className="cv-help" data-hint="what-changed-against">
        {t(answer.before.chosen === 'knownGood' ? 'whatChanged.againstWorking' : 'whatChanged.againstNamed', said)}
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
                  <b>{f.device}</b> {tableName(f.table)} <span className="cv-mono">{f.key || '—'}</span> · {t(`timeline.fact.${f.change}`)}
                  {factColumns(f.columns).map((c) => <span key={c.column}> {columnName(c.column)}: <span className="cv-mono">{c.before || '—'} → {c.after || '—'}</span></span>)}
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
      {answer.more && (
        <p className="cv-help" data-hint="what-changed-more">
          {t('whatChanged.more', { shown: answer.shown, total: answer.total })}{' '}
          {onInFull && <button type="button" className="cv-btn cv-btn-small" data-action="what-changed-in-full" onClick={onInFull}>{t('whatChanged.inFull')}</button>}
        </p>
      )}
    </div>
  );
}
