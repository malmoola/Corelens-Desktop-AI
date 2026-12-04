import { t } from '../i18n';
import type { ChangeTarget } from '../lib/ipc';

/** Text from the safety-net table, its `commands` shown as code. */
function Quoted({ text }: { text: string }) {
  const parts = text.split('`');
  return (
    <>
      {parts.map((p, i) =>
        i % 2 === 1 ? (
          <code key={i} className="cv-mono">
            {p}
          </code>
        ) : (
          <span key={i}>{p}</span>
        ),
      )}
    </>
  );
}

/**
 * What undoes a change on this device, before it is approved: the
 * platform's sentence as Rust words it for this change, and the platform's
 * safety net as data: what the device keeps before the push, whether it
 * reverts by itself and when, what it does at its deadline, the one way a
 * rollback goes once you approve it, what a refused line does, and whether
 * the change outlives a restart. A rollback, a keep or a save has no
 * safety net of its own and shows its sentence alone.
 */
export function WhatUndoes({ target }: { target: ChangeTarget }) {
  const net = target.safetyNet;
  if (!net) {
    return (
      <p className="cv-help" data-hint="undo-sentence">
        <strong>{t('changes.rollback')}</strong> {target.rollbackPlan}
      </p>
    );
  }
  const timer = target.timer ?? null;
  const reverts = timer
    ? t('changes.undo.revertsYes', { count: timer.minutes })
    : net.timer
      ? net.timer.needs
        ? t('changes.undo.revertsNotHere', { needs: net.timer.needs })
        : t('changes.undo.revertsNotHereBare')
      : t('changes.undo.revertsNever');
  return (
    <div className="cv-change-undo" data-region="what-undoes" data-platform={net.platform} data-reverts={timer ? 'yes' : 'no'}>
      <h3>{t('changes.undo.title')}</h3>
      <p className="cv-help" data-hint="undo-sentence">
        {target.rollbackPlan}
      </p>
      <dl className="cv-change-undo-facts">
        <dt>{t('changes.undo.kept')}</dt>
        <dd data-fact="mechanism">
          <Quoted text={net.mechanism} />
        </dd>
        <dt>{t('changes.undo.reverts')}</dt>
        <dd data-fact="reverts">
          <Quoted text={reverts} />
          {timer && (
            <>
              {' '}
              <code className="cv-mono">{timer.command}</code>
            </>
          )}
        </dd>
        {timer && net.atExpiry && (
          <>
            <dt>{t('changes.undo.atExpiry')}</dt>
            <dd data-fact="at-expiry">
              <Quoted text={net.atExpiry} />
            </dd>
          </>
        )}
        <dt>{t('changes.undo.rollback')}</dt>
        <dd data-fact="rollback">
          <Quoted text={net.rollback} /> <span className="cv-help">{t('changes.undo.rollbackApproved')}</span>
        </dd>
        <dt>{t('changes.undo.refused')}</dt>
        <dd data-fact="refused-line">
          <Quoted text={net.refusedLine} />
        </dd>
        <dt>{t('changes.undo.persistence')}</dt>
        <dd data-fact="persistence">
          <Quoted text={net.persistence} />
          {net.save && (
            <>
              {' '}
              {t('changes.undo.save')} <code className="cv-mono">{net.save}</code>
            </>
          )}
        </dd>
      </dl>
    </div>
  );
}
