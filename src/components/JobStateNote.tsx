import { useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, type ChatJob } from '../lib/ipc';

/** Where a long job stands, as every question carries it: open to read, and
 *  to close when the job is over. `changed` turns when it may have moved. */
export function JobStateNote({ changed }: { changed: unknown }) {
  const [job, setJob] = useState<ChatJob | null>(null);
  useEffect(() => {
    let live = true;
    void ipc.jobState().then((j) => {
      if (live) setJob(j);
    }).catch(() => undefined);
    return () => {
      live = false;
    };
  }, [changed]);
  if (!job?.goal || job.done) return null;
  const list = (title: string, items: string[]) => items.length > 0 && (
    <>
      <strong>{title}</strong>
      <ul>{items.map((i, n) => <li key={n}>{i}</li>)}</ul>
    </>
  );
  return (
    <details className="cv-help" data-region="ai-job-state">
      <summary>{t('aiChat.job', { goal: job.goal })} · {t('aiChat.jobCounts', { done: job.completed.length, next: job.next.length, part: job.part + 1 })}</summary>
      {list(t('aiChat.jobDone'), job.completed)}
      {list(t('aiChat.jobNow'), job.inProgress)}
      {list(t('aiChat.jobNext'), job.next)}
      {list(t('aiChat.jobConstraints'), job.constraints)}
      {list(t('aiChat.jobDecisions'), job.decisions)}
      <button type="button" className="cv-btn cv-btn-small" data-action="ai-job-clear" title={t('aiChat.jobClearHint')} onClick={() => void ipc.jobStateClear().then(() => setJob(null)).catch(() => undefined)}>
        {t('aiChat.jobClear')}
      </button>
    </details>
  );
}
