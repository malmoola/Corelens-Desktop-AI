import { useTimes } from './useTimes';
import { useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, type AuditCheck, type AuditScope, type LedgerChainCheck } from '../lib/ipc';
import { problemText } from '../lib/problem';

/** Whether signing a chain that is missing signatures from here on could
 *  make it hold: its records follow one another, and no checkpoint that is
 *  left says otherwise. The backend refuses the others as well. */
export function canSignFromHere(c: LedgerChainCheck): boolean {
  return c.unsigned === 'missing' && !c.chain.broken && !['badSignature', 'rewritten', 'truncated'].includes(c.problem?.kind ?? '');
}

/** What one chain's check says, in a line. */
export function chainVerdict(c: LedgerChainCheck, when: (ms: number) => string): string {
  const broken = c.chain.broken;
  if (broken) return t('ledger.broken', { seq: broken.seq, why: t(`ledger.break.${broken.reason.kind}`) });
  const p = c.problem;
  // What a checkpoint that is left contradicts is said first; otherwise what
  // is missing is, whatever is left of it.
  if (c.unsigned === 'missing' && canSignFromHere(c)) return t('ledger.problem.checkpointMissing');
  if (p) {
    switch (p.kind) {
      case 'badSignature': return t('ledger.problem.badSignature', { seq: p.headSeq });
      case 'rewritten': return t('ledger.problem.rewritten', { seq: p.seq });
      case 'truncated': return t('ledger.problem.truncated', { signed: t('plural.record', { count: p.signedHeadSeq }), end: p.chainEndsAt });
      case 'unpinnedKey': return t(p.declared ? 'ledger.problem.unpinnedDeclared' : 'ledger.problem.unpinned', { key: p.fingerprint });
      case 'unsignedGap': return t('ledger.problem.unsignedGap', { below: p.below, anchor: p.anchorSeq });
      case 'noSignedCheckpoint':
        // Whole, and nothing has signed it yet: said as that, never as a
        // chain somebody changed. One whose checkpoint may be among those
        // gone from the ledger is not it.
        if (c.unsigned === 'notYet') return t('ledger.notSignedYet', { count: c.records });
        return t('ledger.problem.noSignedCheckpoint');
      case 'keyNotPinned': return t('ledger.problem.keyNotPinned');
    }
  }
  const last = c.lastSigned;
  if (!last) return t('ledger.empty');
  if (c.signedFrom) return t('ledger.intactFrom', { seq: c.signedFrom.seq, asked: when(c.signedFrom.atMs), count: c.records, when: when(last.atMs), key: last.fingerprint });
  return t('ledger.intact', { count: c.records, when: when(last.atMs), key: last.fingerprint });
}

/** How a chain is named before its verdict. */
export function chainLabel(name: string, scope: AuditScope['kind'], names: Record<string, string>): string {
  if (name === 'app') return t('ledger.chainApp');
  const project = names[name];
  if (project !== undefined) return t('ledger.chainNamed', { name: project });
  return scope === 'app' ? t('ledger.chainDeleted', { id: name.replace(/^project:/, '') }) : t('ledger.chainProject');
}

/**
 * The ledger checked: every chain of a scope against a key's fingerprint,
 * or the key this computer signs with now, each chain's verdict in words.
 * `names` gives a project chain's label (`project:<id>` → its name); the
 * open project's chain is "This project" where none is given. The
 * application's scope holds no project's chain but a deleted one's that is
 * missing signatures, named by its id, as the record of the deletion does.
 */
export function AuditVerify({ scope, names = {}, onRead }: { scope: AuditScope; names?: Record<string, string>; onRead?: () => void }) {
  const times = useTimes();
  const [key, setKey] = useState('');
  const [check, setCheck] = useState<AuditCheck | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  // Signing from here on asks first: it cannot be taken back.
  const [asking, setAsking] = useState(false);
  // A verdict belongs to the scope it was asked for.
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- local state follows a prop or store value and is reset when it changes
    setCheck(null);
    setProblem(null);
    setAsking(false);
  }, [scope.kind, scope.id]);
  const verify = async (keys: string = key) => {
    setProblem(null);
    setBusy(true);
    try {
      setCheck(await ipc.auditVerify(keys.trim() || null, scope));
      onRead?.();
    } catch (e) {
      setCheck(null);
      setProblem(problemText(e));
    } finally {
      setBusy(false);
    }
  };
  // The chains that are whole and unsigned, signed because the person asked.
  const sign = async (fromHere = false) => {
    setAsking(false);
    setProblem(null);
    setBusy(true);
    try {
      setKey('');
      setCheck(await (fromHere ? ipc.auditSignFromHere(scope) : ipc.auditSign(scope)));
      onRead?.();
    } catch (e) {
      setProblem(problemText(e));
    } finally {
      setBusy(false);
    }
  };
  const toSign = check?.chains.filter((c) => c.unsigned === 'notYet').length ?? 0;
  const missing = check?.chains.filter(canSignFromHere) ?? [];
  const label = (name: string) => chainLabel(name, scope.kind, names);
  return (
    <div className="cv-ai-part" data-region="ai-ledger">
      <h3>{t('ledger.title')}</h3>
      <p className="cv-help">{t(`ledger.hint.${scope.kind}`)}</p>
      <label className="cv-field">
        <span>{t('ledger.keyLabel')}</span>
        <input
          className="cv-input cv-mono cv-input-wide"
          data-field="ledger-key"
          value={key}
          spellCheck={false}
          autoComplete="off"
          placeholder={t('ledger.keyPlaceholder')}
          onChange={(e) => setKey(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') void verify();
          }}
        />
      </label>
      <p className="cv-help" data-hint="ledger-key-hint">{t('ledger.keyHint')}</p>
      <div className="cv-row">
        <button type="button" className="cv-btn cv-btn-small" data-action="ledger-verify" disabled={busy} onClick={() => void verify()}>{t('ledger.verify')}</button>
      </div>
      {check && (
        <div data-region="ledger-result" data-ok={check.chains.length > 0 && check.chains.every((c) => c.ok) ? 'true' : 'false'} role="status">
          <p className="cv-help" data-hint="ledger-pinned">
            {check.pinned.length === 0
              ? t('ledger.noKey')
              : check.pinnedIsCurrent
                ? t('ledger.pinnedCurrent', { key: check.pinned[0] ?? '' })
                : t('ledger.pinnedTyped', { count: check.pinned.length, key: check.pinned.join(', ') })}
          </p>
          {check.currentKey && !check.pinnedIsCurrent && (
            <p className="cv-help" data-hint="ledger-current-key">{t('ledger.currentKey', { key: check.currentKey })}</p>
          )}
          <ul className="cv-ai-activity" data-region="ledger-chains">
            {check.chains.map((c) => (
              <li key={c.name} data-chain={c.name === 'app' ? 'app' : 'project'} data-name={c.name} data-ok={c.ok ? 'true' : 'false'}>
                <strong>{label(c.name)}</strong>{' '}
                <span data-hint="ledger-verdict" className="cv-mono">{chainVerdict(c, times.when)}</span>
                {/* A key change the chain declares: the earlier key is offered, to be checked against beside those checked now. */}
                {c.problem?.kind === 'unpinnedKey' && c.problem.declared && !check.pinned.includes(c.problem.fingerprint) && (() => {
                  const keys = [...check.pinned, c.problem.fingerprint].join(', ');
                  return (
                    <>
                      {' '}
                      <button type="button" className="cv-btn cv-btn-small" data-action="ledger-add-declared-key" disabled={busy} title={t('ledger.addDeclaredKeyHint', { keys })}
                        onClick={() => { setKey(keys); void verify(keys); }}>
                        {t('ledger.addDeclaredKey')}
                      </button>
                    </>
                  );
                })()}
                {c.unsigned === 'missing' && !canSignFromHere(c) && <span className="cv-help" data-hint="ledger-also-missing"> {t('ledger.alsoMissing')}</span>}
                {c.ok && c.unsignedAfter > 0 && <span className="cv-help"> {t('ledger.unsignedAfter', { count: c.unsignedAfter })}</span>}
                {c.owed.length > 0 && <span className="cv-help"> {t('ledger.owed', { count: c.owed.length })}</span>}
                {c.chain.pruned && (
                  <span className="cv-help" data-hint="ledger-pruned"> {t('ledger.pruned', { count: c.chain.pruned.below - 1, anchor: c.chain.pruned.anchorSeq, when: times.when(c.chain.pruned.atMs) })}</span>
                )}
                {c.chain.erased.length > 0 && <span className="cv-help"> {t('ledger.erased', { count: c.chain.erased.length })}</span>}
              </li>
            ))}
          </ul>
          {toSign > 0 && (
            <div className="cv-row" data-region="ledger-unsigned">
              <button type="button" className="cv-btn cv-btn-small" data-action="ledger-sign" disabled={busy} onClick={() => void sign()}>{t('ledger.signNow')}</button>
              <span className="cv-help" data-hint="ledger-sign-hint">{t('ledger.signNowHint', { count: toSign })}</span>
            </div>
          )}
          {missing.length > 0 && (
            <div data-region="ledger-missing">
              <p className="cv-help" data-hint="ledger-missing-hint">{t('ledger.missingHint', { count: missing.length })}</p>
              <div className="cv-row">
                {asking ? (
                  <>
                    <span className="cv-help">{t('ledger.signFromHereAsk', { count: missing.length, names: missing.map((c) => label(c.name).replace(/:$/, '')).join(', ') })}</span>
                    <button type="button" className="cv-btn cv-btn-small" data-action="ledger-sign-from-here-yes" disabled={busy} onClick={() => void sign(true)}>{t('ledger.signFromHereYes')}</button>
                    <button type="button" className="cv-btn cv-btn-small" data-action="ledger-sign-from-here-no" disabled={busy} onClick={() => setAsking(false)}>{t('ledger.signFromHereNo')}</button>
                  </>
                ) : (
                  <button type="button" className="cv-btn cv-btn-small" data-action="ledger-sign-from-here" disabled={busy} onClick={() => setAsking(true)}>{t('ledger.signFromHere')}</button>
                )}
              </div>
            </div>
          )}
        </div>
      )}
      <p className="cv-help" data-hint="ledger-offline">{t('ledger.offline')}</p>
      <p className="cv-help" data-hint="ledger-offline-windows">{t('ledger.offlineWindows')}</p>
      <p className="cv-help" data-hint="ledger-rollback">{t('ledger.rollbackNote')}</p>
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </div>
  );
}
