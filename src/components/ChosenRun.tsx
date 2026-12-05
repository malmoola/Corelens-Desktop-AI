/**
 * The run a panel acts on, as chosen on the run timeline: named with when
 * it was taken, or, when the run in focus holds nothing to check, why not.
 */
import { t } from '../i18n';
import type { RunChoice, RunLike } from '../lib/runChoice';

export function ChosenRun({ choice }: { choice: RunChoice<RunLike & { source: string }> }) {
  if (choice.refused) {
    const { id, why } = choice.refused;
    return <p className="cv-help is-warning" data-region="chosen-run" data-refused={id} data-why={why}>{t('runChoice.refused', { id, why: t(`runChoice.why.${why}`) })}</p>;
  }
  const r = choice.run;
  if (!r) return <p className="cv-help" data-region="chosen-run">{t('runChoice.none')}</p>;
  const args = { id: r.id, when: new Date(r.startedMs).toLocaleString(), source: t(r.source === 'import' ? 'runChoice.source.import' : 'runChoice.source.live') };
  return <p className="cv-help" data-region="chosen-run" data-run={r.id}>{choice.newest ? t('runChoice.newest', args) : t('runChoice.chosen', args)}</p>;
}
