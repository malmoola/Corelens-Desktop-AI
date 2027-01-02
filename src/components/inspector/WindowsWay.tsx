import { useEffect, useState } from 'react';

import { t } from '../../i18n';
import { confirmInApp } from '../../lib/ask';
import { ipc } from '../../lib/ipc';
import { wayOf, withWay, type WindowsWay as Way } from '../../lib/windowsWay';

/** The choice of how this one Windows server is reached. HTTP is confirmed
 *  before it is kept, and its warning stays while it is chosen. */
export function WindowsWay({ address }: { address: string }) {
  // Undefined until the project's setting has been read.
  const [kept, setKept] = useState<{ address: string; way: Way } | undefined>(undefined);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let gone = false;
    void ipc.getSettings()
      .then((s) => { if (!gone) setKept({ address, way: wayOf(s.windowsWinRmServers, address) }); })
      .catch(() => undefined);
    return () => { gone = true; };
  }, [address]);
  const read = kept?.address === address;
  const way = read ? kept.way : 'ssh';

  const choose = async (next: Way) => {
    setProblem(null);
    if (next === 'http' && !(await confirmInApp(t('windowsWay.confirm', { address }), { yes: t('windowsWay.confirmYes'), no: t('windowsWay.confirmNo'), danger: true }))) return;
    try {
      // Read again first: another server's may have changed since.
      const now = (await ipc.getSettings()).windowsWinRmServers;
      await ipc.setSetting('windowsWinRmServers', withWay(now, address, next));
      setKept({ address, way: next });
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <>
      <label className="cv-field">
        <span>{t('windowsWay.label')}</span>
        <select data-field="windows-way" value={way} disabled={!address || !read} onChange={(e) => void choose(e.target.value as Way)}>
          <option value="ssh">{t('windowsWay.ssh')}</option>
          <option value="https">{t('windowsWay.https')}</option>
          <option value="http">{t('windowsWay.http')}</option>
        </select>
      </label>
      <p className="cv-help">{t('windowsWay.note')}</p>
      {way === 'https' && <p className="cv-help">{t('windowsWay.httpsNote')}</p>}
      {way === 'http' && <p className="cv-help cv-update-problem" role="alert" data-hint="windows-http-warning">{t('windowsWay.httpWarning')}</p>}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </>
  );
}
