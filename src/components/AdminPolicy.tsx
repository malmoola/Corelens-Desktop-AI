import { t } from '../i18n';
import { managedBy } from '../lib/adminPolicy';
import { usePolicy } from '../state/policy';

/** The policy as it holds now; `null` when nothing is read. */
export function useAdminPolicy() {
  return usePolicy((s) => s.policy);
}

/**
 * "Managed by your organisation", beside a control the policy sets, with
 * where the policy was read: the first of the keys given that is set.
 * Nothing when the policy leaves them all alone.
 */
export function ManagedNote({ policyKey }: { policyKey: string | string[] }) {
  const policy = useAdminPolicy();
  const entry = (Array.isArray(policyKey) ? policyKey : [policyKey]).map((k) => managedBy(policy, k)).find(Boolean);
  if (!entry) return null;
  return (
    <span className="cv-help cv-managed" data-managed={entry.key} title={t('policy.from', { origin: entry.origin })}>
      {t('policy.managed')}
    </span>
  );
}

/** Settings → Support: each key the policy sets, its value and origin, and what could not be read. */
export function PolicySummary() {
  const policy = useAdminPolicy();
  return (
    <div className="cv-policy" data-region="admin-policy">
      <h3>{t('policy.title')}</h3>
      {!policy || policy.entries.length === 0 ? (
        <p className="cv-help" data-hint="policy-none">{t('policy.none')}</p>
      ) : (
        <table className="cv-table" data-field="policy-entries">
          <thead>
            <tr>
              <th scope="col">{t('policy.key')}</th>
              <th scope="col">{t('policy.value')}</th>
              <th scope="col">{t('policy.origin')}</th>
            </tr>
          </thead>
          <tbody>
            {policy.entries.map((e) => (
              <tr key={e.key} data-policy-key={e.key}>
                <td className="cv-mono">{e.key}</td>
                <td className="cv-mono">{e.value}</td>
                <td className="cv-mono">{e.origin}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {policy && policy.problems.length > 0 && (
        <ul className="cv-error" data-field="policy-problems">
          {policy.problems.map((p) => <li key={p}>{p}</li>)}
        </ul>
      )}
      {policy && policy.looked.length > 0 && (
        <p className="cv-help" data-hint="policy-looked">{t('policy.looked', { places: policy.looked.join('; ') })}</p>
      )}
    </div>
  );
}

/**
 * The second approver's name, asked in an approval dialog only while the
 * policy requires one. The backend checks it is someone other than the
 * person asking and keeps it in the change record and the ledger.
 */
export function ApproverField({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  if (!useAdminPolicy()?.requireApprover) return null;
  return (
    <label className="cv-field" data-region="change-approver">
      <span>{t('changes.approver')} <ManagedNote policyKey="requireApprover" /></span>
      <input type="text" className="cv-input" data-field="change-approver" value={value} autoComplete="off" spellCheck={false} maxLength={100} onChange={(e) => onChange(e.target.value)} />
      <span className="cv-help">{t('changes.approverHint')}</span>
    </label>
  );
}
