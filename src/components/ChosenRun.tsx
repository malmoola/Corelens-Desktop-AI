/**
 * The run a panel acts on, as chosen on the run timeline: named with when
 * it was taken, or, when the run in focus holds nothing to check, why not.
 */
import { useTimes } from './useTimes';
import { t } from '../i18n';
import type { RunChoice, RunLike } from '../lib/runChoice';

export function ChosenRun({ choice }: { choice: RunChoice<RunLike & { source: string }> }) {
  const times = useTimes();
  if (choice.refused) {
    const { id, why, startedMs } = choice.refused;
    return <p className="cv-help is-warning" data-region="chosen-run" data-refused={id} data-why={why}>{t('runChoice.refused', { when: times.when(startedMs), why: t(`runChoice.why.${why}`) })}</p>;
  }
  const r = choice.run;
  if (!r) return <p className="cv-help" data-region="chosen-run">{t('runChoice.none')}</p>;
  const args = { when: times.when(r.startedMs), source: t(r.source === 'import' ? 'runChoice.source.import' : 'runChoice.source.live') };
  return <p className="cv-help" data-region="chosen-run" data-run={r.id}>{choice.newest ? t('runChoice.newest', args) : t('runChoice.chosen', args)}</p>;
}
