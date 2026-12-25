import { useCallback, useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, type MerakiAppKey } from '../lib/ipc';
import { useStore } from '../state/store';
import { ChromeIcon } from './chromeIcons';
import { confirmInApp } from '../lib/ask';
import { problemText } from '../lib/problem';
import { useSectionShown } from './settingsSection';

/** Says once, in the status line, that a project's Meraki key became the application's. */
export function sayMerakiKeyMoved(status: MerakiAppKey) {
  if (status.movedFrom) useStore.getState().setStatusMessage(t('merakiKey.moved', { label: status.movedFrom }));
}

/**
 * The application's Meraki Dashboard API key, one for every project. The
 * key never reaches the page: it is copied, then Paste key has the
 * backend read the clipboard, seal the key in the vault and empty the
 * clipboard.
 */
export function MerakiKeySettings({ id }: { id: string }) {
  const [status, setStatus] = useState<MerakiAppKey | null>(null);
  const [label, setLabel] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  const refresh = useCallback(async () => {
    try {
      const now = await ipc.merakiAppKey();
      sayMerakiKeyMoved(now);
      setStatus(now);
    } catch (e) {
      setError(problemText(e));
    }
  }, []);

  // The key goes with the vault, which is discarded in the section above.
  const shown = useSectionShown('merakikey');
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- reads the key's state from the backend each time the section is shown
    if (shown) void refresh();
  }, [refresh, shown]);

  const paste = async () => {
    setBusy(true);
    setError('');
    try {
      await ipc.merakiAppKeySave(label.trim() || null);
      setLabel('');
      await refresh();
    } catch (e) {
      setError(problemText(e));
    } finally {
      setBusy(false);
    }
  };

  const forget = async () => {
    if (!(await confirmInApp(t('merakiKey.forgetAsk'), { yes: t('merakiKey.forget'), no: t('ask.keep'), danger: true }))) return;
    setBusy(true);
    setError('');
    try {
      await ipc.merakiAppKeyForget();
      await refresh();
    } catch (e) {
      setError(problemText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section id={id} className="cv-settings-block" data-region="meraki-key">
      <h2>
        {t('merakiKey.title')}{' '}
        <span className="cv-help" role="img" tabIndex={0} title={t('merakiKey.howTo')} aria-label={t('merakiKey.howTo')} data-hint="meraki-key-how">
          <ChromeIcon name="help" size={14} />
        </span>
      </h2>
      <p className="cv-help">{t('merakiKey.hint')}</p>
      <p className="cv-help" data-hint="meraki-key-state" role="status">
        {status?.set ? t('merakiKey.set', { label: status.label }) : t('merakiKey.notSet')}
      </p>
      <div className="cv-row">
        <label className="cv-field">
          <span>{t('merakiKey.label')}</span>
          <input className="cv-input" value={label} maxLength={80} placeholder={t('merakiKey.labelPlaceholder')}
            onChange={(e) => setLabel(e.target.value)} />
        </label>
        <button type="button" className="cv-btn" data-action="meraki-key-paste" disabled={busy} onClick={() => void paste()}>
          {status?.set ? t('merakiKey.replace') : t('merakiKey.paste')}
        </button>
        {status?.set && (
          <button type="button" className="cv-btn" data-action="meraki-key-forget" disabled={busy} onClick={() => void forget()}>
            {t('merakiKey.forget')}
          </button>
        )}
      </div>
      {error && <p className="cv-notice" role="alert">{error}</p>}
    </section>
  );
}
