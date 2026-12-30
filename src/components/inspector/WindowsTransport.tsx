import { useEffect, useState } from 'react';

import { t } from '../../i18n';
import { confirmInApp } from '../../lib/ask';
import { ipc } from '../../lib/ipc';
import { accessCommands, thisComputerFor } from '../../lib/windowsAccess';
import { httpAllowed, showsWindowsTransport, withHttp } from '../../lib/windowsHttp';
import { useStore } from '../../state/store';

/**
 * How Corelens reaches this device where it is a Windows server: over
 * HTTPS with the certificate checked, unless the person allows
 * unencrypted HTTP for this one server here. The warning stands beside
 * the switch whether it is on or off, and switching it on is confirmed.
 *
 * Below it stand the commands that open the server for HTTPS and close
 * it again ([`AccessCommands`]): text for the server's administrator,
 * which Corelens never runs.
 *
 * Shown only on a device that may be a Windows server
 * (`showsWindowsTransport`): one drawn as a server, one whose own login
 * is saved for Windows, or one HTTP is already allowed for.
 */
export function WindowsTransport({ address, deviceType, credentialId, onOpen }: { address: string; deviceType: string; credentialId?: string; onOpen?: () => void }) {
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
      <AccessCommands address={address} />
      {onOpen && (
        <>
          <button type="button" className="cv-btn" data-action="windows-open" disabled={!address} onClick={onOpen}>{t('windows.open')}</button>
          <p className="cv-help">{t('windows.openHint')}</p>
        </>
      )}
    </details>
  );
}

/**
 * The two blocks of commands that turn HTTPS access on for this server,
 * from this computer alone, and off again. This computer's address is
 * read from its own interfaces and can be corrected; nothing is shown
 * until both ends are known.
 */
function AccessCommands({ address }: { address: string }) {
  // What the person typed for this computer; until then, what was found.
  const [typed, setTyped] = useState<string | null>(null);
  const [found, setFound] = useState<{ address: string; from: string } | null>(null);
  const [copied, setCopied] = useState<'on' | 'off' | null>(null);
  useEffect(() => {
    let gone = false;
    void ipc.localNetworks()
      .then((nets) => { if (!gone) setFound({ address, from: thisComputerFor(address, nets) ?? '' }); })
      .catch(() => undefined);
    return () => { gone = true; };
  }, [address]);
  const from = typed ?? (found?.address === address ? found.from : '');
  const made = accessCommands(address, from);
  const copy = (which: 'on' | 'off', text: string) => {
    void navigator.clipboard?.writeText(text).then(() => setCopied(which), () => undefined);
  };
  return (
    <div data-region="windows-access">
      <strong>{t('windowsAccess.title')}</strong>
      <p className="cv-help">{t('windowsAccess.lead')}</p>
      <label className="cv-field">
        <span>{t('windowsAccess.from')}</span>
        <input type="text" data-field="windows-access-from" value={from} spellCheck={false}
          onChange={(e) => { setTyped(e.target.value); setCopied(null); }} />
      </label>
      {!made && <p className="cv-help" data-hint="windows-access-missing">{t(address ? 'windowsAccess.needFrom' : 'windowsHttp.noAddress')}</p>}
      {made && (
        <>
          <p className="cv-help">{t('windowsAccess.onLead', { from: from.trim() })}</p>
          <pre className="cv-mono cv-access-commands" data-field="windows-access-on">{made.on}</pre>
          <button type="button" className="cv-btn cv-btn-small" data-action="copy-windows-access-on" onClick={() => copy('on', made.on)}>
            {t(copied === 'on' ? 'windowsAccess.copied' : 'windowsAccess.copyOn')}
          </button>
          <p className="cv-help">{t('windowsAccess.offLead')}</p>
          <pre className="cv-mono cv-access-commands" data-field="windows-access-off">{made.off}</pre>
          <button type="button" className="cv-btn cv-btn-small" data-action="copy-windows-access-off" onClick={() => copy('off', made.off)}>
            {t(copied === 'off' ? 'windowsAccess.copied' : 'windowsAccess.copyOff')}
          </button>
          <p className="cv-help">{t('windowsAccess.notes')}</p>
        </>
      )}
    </div>
  );
}
