import { useEffect, useState } from 'react';

import { t } from '../../i18n';
import { confirmInApp } from '../../lib/ask';
import { ipc } from '../../lib/ipc';
import { httpAllowed, showsWindowsTransport, withHttp } from '../../lib/windowsHttp';
import { useStore } from '../../state/store';

/**
 * How Corelens reaches this device where it is a Windows server: over
 * HTTPS with the certificate checked, unless the person allows
 * unencrypted HTTP for this one server here. The warning stands beside
 * the switch whether it is on or off, and switching it on is confirmed.
 *
 * Shown only on a device that may be a Windows server
 * (`showsWindowsTransport`): one drawn as a server, one whose own login
 * is saved for Windows, or one HTTP is already allowed for.
 */
export function WindowsTransport({ address, deviceType, credentialId }: { address: string; deviceType: string; credentialId?: string }) {
  // Undefined until the project's setting has been read.
  const [kept, setKept] = useState<{ address: string; list: string } | undefined>(undefined);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    let gone = false;
    void ipc.getSettings()
      .then((s) => { if (!gone) setKept({ address, list: s.windowsHttpServers ?? '' }); })
      .catch(() => undefined);
    return () => { gone = true; };
  }, [address]);

  // The kind of the device's own saved login, read again whenever the
  // vault changes; null while it is not known (no login, a locked vault).
  const vaultRevision = useStore((s) => s.vaultRevision);
  const [own, setOwn] = useState<{ id: string; kind: string } | null>(null);
  useEffect(() => {
    let gone = false;
    if (!credentialId) return undefined;
    void ipc.listCredentials()
      .then((all) => {
        const login = all.find((c) => c.id === credentialId);
        if (!gone && login) setOwn({ id: login.id, kind: login.kind });
      })
      .catch(() => undefined);
    return () => { gone = true; };
  }, [credentialId, vaultRevision]);
  const ownLoginKind = credentialId && own?.id === credentialId ? own.kind : null;

  const read = kept?.address === address;
  const on = read && httpAllowed(kept.list, address);
  const turn = async (allowed: boolean) => {
    setProblem(null);
    if (allowed && !(await confirmInApp(t('windowsHttp.confirm', { address }), { yes: t('windowsHttp.confirmYes'), no: t('windowsHttp.confirmNo'), danger: true }))) return;
    try {
      // Read again first: another server may have been allowed since.
      const now = (await ipc.getSettings()).windowsHttpServers ?? '';
      const next = withHttp(now, address, allowed);
      await ipc.setSetting('windowsHttpServers', next);
      setKept({ address, list: next ?? '' });
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };

  if (!showsWindowsTransport({ deviceType, ownLoginKind, allowed: on })) return null;
  return (
    <details className="cv-server-transport" data-region="windows-transport">
      <summary>{t('windowsHttp.title')}</summary>
      <p className="cv-help">{t('windowsHttp.default')}</p>
      <label className="cv-check">
        <input type="checkbox" data-field="windows-http" checked={on} disabled={!address || !read}
          onChange={(e) => void turn(e.target.checked)} />
        {t('windowsHttp.allow')}
      </label>
      <p className={on ? 'cv-help cv-update-problem' : 'cv-help'} role={on ? 'alert' : undefined} data-hint="windows-http-warning">{t('windowsHttp.warning')}</p>
      {!address && <p className="cv-help">{t('windowsHttp.noAddress')}</p>}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </details>
  );
}
