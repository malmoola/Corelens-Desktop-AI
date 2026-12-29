import { useEffect, useState } from 'react';

import { t } from '../../i18n';
import { confirmInApp } from '../../lib/ask';
import { ipc } from '../../lib/ipc';
import { httpAllowed, withHttp } from '../../lib/windowsHttp';

/**
 * How Corelens reaches this device where it is a Windows server: over
 * HTTPS with the certificate checked, unless the person allows
 * unencrypted HTTP for this one server here. The warning stands beside
 * the switch whether it is on or off, and switching it on is confirmed.
 */
export function WindowsTransport({ address }: { address: string }) {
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
