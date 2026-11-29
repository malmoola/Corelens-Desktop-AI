import { useEffect, useState } from 'react';

import { ipc, isDesktop, type HostKeyRow } from '../lib/ipc';
import { t } from '../i18n';

/**
 * The SSH host keys the open project has remembered, and the ways to forget
 * them. Drawn inside a project only: a host key names an address, and an
 * address is a customer's.
 *
 * Corelens records a device's key the first time it connects and refuses to
 * connect again if it changes. That is the right default — a changed key is
 * either a rebuilt device or someone in the middle, and those look identical
 * from here — but it needs a way out, because switches genuinely do get
 * replaced. Forgetting is deliberate and visible rather than a warning
 * somebody clicks through.
 */
export function HostKeySettings() {
  const [keys, setKeys] = useState<HostKeyRow[]>([]);
  const [confirming, setConfirming] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  const refresh = () => {
    void ipc
      .listHostKeys()
      .then(setKeys)
      .catch(() => setKeys([]));
  };

  useEffect(refresh, []);

  const clearAll = () => {
    void ipc.clearHostKeys().then((n) => {
      setConfirming(false);
      setMessage(
        n === 0
          ? 'There were none to forget.'
          : `Forgot ${t('plural.hostKey', { count: n })}. The next connection to each device is treated as first contact.`,
      );
      refresh();
    });
  };

  const forget = (host: string) => {
    // The row's own id, whole, which the command removes as it is given.
    // It was cut at its first colon to make an address and a port: a pinned
    // certificate's (`tls:192.0.2.10:443`) became the host "tls", an IPv6
    // host's (`[2001:db8::1]:22`) became "[2001", nothing was removed, and
    // the line said it had been.
    void ipc.forgetHostKey(host, 22).then((removed) => {
      setMessage(removed ? t('hostKeySettings.forgot', { host }) : t('hostKeySettings.notForgotten', { host }));
      refresh();
    });
  };

  if (!isDesktop) return null;

  return (
    <section className="cv-hostkeys">
      <h2>{t('hostKeySettings.sshHostKeys')}</h2>

      {keys.length === 0 ? (
        <p className="cv-help">
          {t('hostKeySettings.noneRememberedYetCorelens')}
        </p>
      ) : (
        <>
          <p className="cv-help">
            {t('hostKeySettings.recordedOnFirstContact')} {t('hostKeySettings.thisProjectOnly')}
          </p>
          <table className="cv-table cv-hostkey-table">
            <thead>
              <tr>
                <th>{t('hostKeySettings.device')}</th>
                <th>{t('hostKeySettings.fingerprint')}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {keys.map((k) => (
                <tr key={k.host}>
                  <td className="cv-mono">{k.host}</td>
                  <td className="cv-mono cv-fingerprint">{k.fingerprint}</td>
                  <td>
                    <button type="button" className="cv-btn cv-btn-small" onClick={() => forget(k.host)}>
                      Forget
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      )}

      <div className="cv-hostkey-actions">
        {confirming ? (
          <>
            <span className="cv-help">
              Forget all {t('plural.rememberedKey', { count: keys.length })}? Every device
              becomes first contact again, and a key that has changed will be accepted silently.
            </span>
            <button type="button" className="cv-btn cv-btn-small" onClick={() => setConfirming(false)}>
              {t('hostKeySettings.keepThem')}
            </button>
            <button type="button" className="cv-btn cv-btn-small cv-btn-danger" onClick={clearAll}>
              {t('hostKeySettings.forgetAll')}
            </button>
          </>
        ) : (
          <button type="button" className="cv-btn cv-btn-small" disabled={keys.length === 0}
            onClick={() => { setMessage(null); setConfirming(true); }}>
            {t('hostKeySettings.clearSavedHostKeys')}
          </button>
        )}
      </div>

      {message && <p className="cv-help cv-hostkey-message">{message}</p>}
    </section>
  );
}
