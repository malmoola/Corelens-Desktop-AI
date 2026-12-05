import { useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, type AuditCheck, type AuditScope, type LedgerChainCheck } from '../lib/ipc';

/** What one chain's check says, in a line. */
export function chainVerdict(c: LedgerChainCheck): string {
  const broken = c.chain.broken;
  if (broken) return t('ledger.broken', { seq: broken.seq, why: t(`ledger.break.${broken.reason.kind}`) });
  const p = c.problem;
  if (p) {
    switch (p.kind) {
      case 'badSignature': return t('ledger.problem.badSignature', { seq: p.headSeq });
      case 'rewritten': return t('ledger.problem.rewritten', { seq: p.seq });
      case 'truncated': return t('ledger.problem.truncated', { signed: p.signedHeadSeq, end: p.chainEndsAt });
      case 'unpinnedKey': return t(p.declared ? 'ledger.problem.unpinnedDeclared' : 'ledger.problem.unpinned', { key: p.fingerprint });
      case 'unsignedGap': return t('ledger.problem.unsignedGap', { below: p.below, anchor: p.anchorSeq });
      case 'noSignedCheckpoint': return t('ledger.problem.noSignedCheckpoint');
      case 'keyNotPinned': return t('ledger.problem.keyNotPinned');
    }
  }
  const last = c.lastSigned;
  if (!last) return t('ledger.empty');
  return t('ledger.intact', { count: c.records, when: new Date(last.atMs).toLocaleString(), key: last.fingerprint });
}

/**
 * The ledger checked: every chain of a scope against a key's fingerprint,
 * or the key this computer signs with now, each chain's verdict in words.
 * `names` gives a project chain's label (`project:<id>` → its name); the
 * open project's chain is "This project" where none is given.
 */
export function AuditVerify({ scope, names = {} }: { scope: AuditScope; names?: Record<string, string> }) {
  const [key, setKey] = useState('');
  const [check, setCheck] = useState<AuditCheck | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  // A verdict belongs to the scope it was asked for.
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- local state follows a prop or store value and is reset when it changes
    setCheck(null);
    setProblem(null);
  }, [scope.kind, scope.id]);
  const verify = async () => {
    setProblem(null);
    setBusy(true);
    try {
      setCheck(await ipc.auditVerify(key.trim() || null, scope));
    } catch (e) {
      setCheck(null);
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const label = (name: string) =>
    name === 'app' ? t('ledger.chainApp') : names[name] !== undefined ? t('ledger.chainNamed', { name: names[name] }) : t('ledger.chainProject');
  return (
    <div className="cv-ai-part" data-region="ai-ledger">
      <h3>{t('ledger.title')}</h3>
      <p className="cv-help">{t(`ledger.hint.${scope.kind}`)}</p>
      <label className="cv-field">
        <span>{t('ledger.keyLabel')}</span>
        <input
          className="cv-input cv-mono"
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
                <span data-hint="ledger-verdict" className="cv-mono">{chainVerdict(c)}</span>
                {c.ok && c.unsignedAfter > 0 && <span className="cv-help"> {t('ledger.unsignedAfter', { count: c.unsignedAfter })}</span>}
                {c.owed.length > 0 && <span className="cv-help"> {t('ledger.owed', { count: c.owed.length })}</span>}
                {c.chain.pruned && (
                  <span className="cv-help" data-hint="ledger-pruned"> {t('ledger.pruned', { count: c.chain.pruned.below - 1, anchor: c.chain.pruned.anchorSeq, when: new Date(c.chain.pruned.atMs).toLocaleString() })}</span>
                )}
                {c.chain.erased.length > 0 && <span className="cv-help"> {t('ledger.erased', { count: c.chain.erased.length })}</span>}
              </li>
            ))}
          </ul>
        </div>
      )}
      <p className="cv-help" data-hint="ledger-offline">{t('ledger.offline')}</p>
      <p className="cv-help" data-hint="ledger-offline-windows">{t('ledger.offlineWindows')}</p>
      <p className="cv-help" data-hint="ledger-rollback">{t('ledger.rollbackNote')}</p>
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </div>
  );
}
