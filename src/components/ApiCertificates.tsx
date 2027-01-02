import { useCallback, useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, isDesktop, type WaitingCertificate } from '../lib/ipc';
import { problemText } from '../lib/problem';

const APPROVED = { api: 'apiCertificates.approved', winrm: 'apiCertificates.approvedWinRm', windows: 'apiCertificates.approvedWindows', ssh: 'apiCertificates.approvedDevice' } as const;
const HINT = { api: 'apiCertificates.approveHint', winrm: 'apiCertificates.approveWinRmHint', windows: 'apiCertificates.approveWindowsHint', ssh: 'apiCertificates.approveDeviceHint' } as const;
/** The kinds an assistant's session waits on. Kept here, so that the list stays the same one from drawing to drawing. */
export const ASSISTANT_KINDS = ['windows', 'winrm', 'ssh'] as const;
export const WINDOWS_ONLY = ['windows', 'winrm'] as const;
/** The port not worth showing: the usual one of each kind. */
const USUAL = { api: 443, winrm: 5986, windows: 22, ssh: 22 } as const;

/**
 * The certificates of device APIs and of Windows servers reached over
 * WinRM, the SSH host keys of machines a Windows
 * login would go to, and those of devices an assistant would sign in to,
 * that were met for the first time. No login
 * is sent to one until the person approves it here, by the fingerprint shown.
 * Nothing is drawn while none waits; `only` leaves out the other kinds. `watch` changes when there may be new
 * ones: a collection that ended, the section being shown.
 */
export function ApiCertificates({ watch, only, onApproved }: { watch: unknown; only?: readonly WaitingCertificate['kind'][]; onApproved?: () => void }) {
  const [waiting, setWaiting] = useState<WaitingCertificate[]>([]);
  const [note, setNote] = useState('');
  const [problem, setProblem] = useState('');
  const [busy, setBusy] = useState(false);

  const reload = useCallback(() => {
    void ipc.apiCertificatesWaiting().then((w) => setWaiting((w ?? []).filter((c) => !only || only.includes(c.kind)))).catch(() => setWaiting([]));
  }, [only]);
  useEffect(() => reload(), [reload, watch]);

  const decide = (c: WaitingCertificate, approve: boolean) => {
    setBusy(true);
    setNote('');
    setProblem('');
    ipc
      .apiCertificateDecide(c, approve)
      .then(() => {
        setNote(t(approve ? (APPROVED[c.kind]) : 'apiCertificates.refused', { host: c.host }));
        if (approve) onApproved?.();
      })
      .catch((e: unknown) => setProblem(problemText(e)))
      .finally(() => {
        setBusy(false);
        reload();
      });
  };

  if (!isDesktop || (waiting.length === 0 && !note && !problem)) return null;
  return (
    <div data-region="api-certificates">
      {waiting.length > 0 && (
        <>
          <h3>{t('apiCertificates.title')}</h3>
          <p className="cv-help">{t('apiCertificates.lead')}</p>
          <table className="cv-table cv-hostkey-table">
            <thead>
              <tr><th>{t('apiCertificates.address')}</th><th>{t('apiCertificates.certificate')}</th><th /></tr>
            </thead>
            <tbody>
              {waiting.map((c) => (
                <tr key={`${c.kind}:${c.host}:${c.port}`} data-host={c.host}>
                  <td className="cv-mono">{c.port === USUAL[c.kind] ? c.host : `${c.host}:${c.port}`}</td>
                  <td>
                    {c.kind === 'winrm' && <div>{t('apiCertificates.winRmCertificate')}</div>}
                    <div>{c.kind === 'windows' || c.kind === 'ssh' ? t(c.kind === 'windows' ? 'apiCertificates.windowsKey' : 'apiCertificates.deviceKey') : t('apiCertificates.named', { subject: c.certificate.subject || '?', issuer: c.certificate.issuer || '?' })}</div>
                    {c.certificate.validUntil && (
                      <div className={c.certificate.expired ? 'cv-warn' : undefined}>
                        {t(c.certificate.expired ? 'apiCertificates.expired' : 'apiCertificates.until', { when: c.certificate.validUntil })}
                      </div>
                    )}
                    <div className="cv-mono cv-fingerprint">{c.certificate.fingerprint}</div>
                  </td>
                  <td>
                    <button type="button" className="cv-btn cv-btn-small" data-action="api-certificate-approve" title={t(HINT[c.kind])} disabled={busy}
                      onClick={() => decide(c, true)}>{t('apiCertificates.approve')}</button>
                    <button type="button" className="cv-btn cv-btn-small" data-action="api-certificate-refuse" title={t('apiCertificates.refuseHint')} disabled={busy}
                      onClick={() => decide(c, false)}>{t('apiCertificates.refuse')}</button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      )}
      {note && <p className="cv-help" role="status">{note}</p>}
      {problem && <p className="cv-error" role="alert">{problem}</p>}
    </div>
  );
}
