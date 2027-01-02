import { useEffect, useState } from 'react';

import { t } from '../../i18n';
import { ipc } from '../../lib/ipc';
import { showsWindowsServer } from '../../lib/windowsServer';
import { useStore } from '../../state/store';
import { WindowsWay } from './WindowsWay';

/**
 * How Corelens reaches this device where it is a Windows server: over
 * SSH, through the server's own OpenSSH service, with the login saved for
 * Windows servers, or over WinRM where that is chosen for it here; and
 * the button that opens a session on it in the terminal. The SSH port is
 * the device's own, and the guide says how the service is switched on.
 *
 * Shown only on a device that may be a Windows server
 * (`showsWindowsServer`): one drawn as a server, or one whose own login
 * is saved for Windows.
 */
export function WindowsServer({ address, deviceType, credentialId, onOpen }: { address: string; deviceType: string; credentialId?: string; onOpen?: () => void }) {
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

  if (!showsWindowsServer({ deviceType, ownLoginKind })) return null;
  return (
    <details className="cv-server-transport" data-region="windows-server">
      <summary>{t('windowsServer.title')}</summary>
      <p className="cv-help" data-hint="windows-server-how">{t('windowsServer.how')}</p>
      <p className="cv-help" data-hint="windows-server-guide">{t('windowsServer.guide')}</p>
      <WindowsWay address={address} />
      {!address && <p className="cv-help">{t('windowsServer.noAddress')}</p>}
      {onOpen && (
        <>
          <button type="button" className="cv-btn" data-action="server-open" disabled={!address} onClick={onOpen}>{t('windowsServer.open')}</button>
          <p className="cv-help">{t('windowsServer.openHint')}</p>
        </>
      )}
    </details>
  );
}
