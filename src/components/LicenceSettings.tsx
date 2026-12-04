import { useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, isDesktop, type LicenceView } from '../lib/ipc';
import { licenceNotice, licenceSentence } from '../lib/licence';
import { useStore } from '../state/store';

/** The licence state as Rust last worked it out, kept current by its event. */
export function useLicence(): [LicenceView | null, (v: LicenceView) => void] {
  const [view, setView] = useState<LicenceView | null>(null);
  useEffect(() => {
    let live = true;
    let un: (() => void) | null = null;
    ipc.licenceStatus().then((v) => { if (live) setView(v); }).catch(() => {});
    void ipc.onLicence((v) => { if (live) setView(v); }).then((f) => { if (live) un = f; else f(); }).catch(() => {});
    return () => { live = false; un?.(); };
  }, []);
  return [view, setView];
}

/**
 * Settings → Licence: the state in a sentence, the licence's details, the
 * button that loads a licence file, and what read-only keeps and stops.
 * Loading is never refused, whatever the state.
 */
export function LicenceSettings() {
  const [view, setView] = useLicence();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null);
  const load = async () => {
    setBusy(true);
    setSaid(null);
    try {
      const v = await ipc.licenceLoad();
      if (v) {
        setView(v);
        setSaid({ ok: true, text: t('licence.loaded') });
      }
    } catch (e) {
      setSaid({ ok: false, text: t('licence.loadFailed', { why: String(e) }) });
    } finally {
      setBusy(false);
    }
  };
  const tone = view ? licenceNotice(view)?.tone : undefined;
  return (
    <section id="settings-licence" data-settings-section="licence" className="cv-settings-block" data-region="licence">
      <h2>{t('licence.title')}</h2>
      <p className="cv-help">{t('licence.hint')}</p>
      {view && (
        <>
          <p className={`cv-licence-state${tone ? ` is-${tone}` : ''}`} data-field="licence-state" data-state={view.state} role="status">
            {licenceSentence(view)}
          </p>
          {view.licenceId && (
            <dl className="cv-licence-details" data-field="licence-details">
              <dt>{t('licence.detail.id')}</dt><dd className="cv-mono">{view.licenceId}</dd>
              <dt>{t('licence.detail.customer')}</dt><dd>{view.customer}</dd>
              <dt>{t('licence.detail.expiry')}</dt><dd>{view.expiry}</dd>
              <dt>{t('licence.detail.seats')}</dt><dd>{view.seats}</dd>
              {view.features.length > 0 && <><dt>{t('licence.detail.features')}</dt><dd>{view.features.join(', ')}</dd></>}
            </dl>
          )}
          {view.problem && <p className="cv-help" data-field="licence-problem">{t('licence.problem', { why: view.problem })}</p>}
          {view.clockBack && <p className="cv-help" data-field="licence-clock">{t('licence.clockBack')}</p>}
          {view.state !== 'notRequired' && isDesktop && (
            <div className="cv-row">
              <button type="button" className="cv-btn" data-action="licence-load" disabled={busy} onClick={() => void load()}>
                {busy ? t('licence.loading') : t('licence.load')}
              </button>
            </div>
          )}
          {said && <p className={said.ok ? 'cv-help' : 'cv-licence-state is-readOnly'} role={said.ok ? 'status' : 'alert'} data-field="licence-said">{said.text}</p>}
          {view.state !== 'notRequired' && (
            <div className="cv-licence-means" data-field="licence-read-only-means">
              <h3>{t('licence.readOnly.title')}</h3>
              <ul>
                <li>{t('licence.readOnly.keeps')}</li>
                <li>{t('licence.readOnly.waits')}</li>
              </ul>
            </div>
          )}
        </>
      )}
    </section>
  );
}

/**
 * The licence in one short line, for the top bar and the start screen: the
 * trial's days, an expiry close by, or read-only. Nothing while licensed.
 * Pressing it opens Settings → Licence (closing the project first, as the
 * application's settings live on the start screen).
 */
export function LicenceNotice({ compact = false }: { compact?: boolean } = {}) {
  const [view] = useLicence();
  const notice = licenceNotice(view);
  if (!notice) return null;
  const open = async () => {
    const s = useStore.getState();
    if (s.meta) {
      await s.closeProject();
      if (useStore.getState().meta) return;
    }
    useStore.getState().setAppSettings('licence');
  };
  return (
    <button type="button" className={`cv-btn cv-licence-notice is-${notice.tone}`} data-action="licence-notice" data-tone={notice.tone}
      title={t('licence.notice.title', { text: notice.text })} onClick={() => void open()}>
      {compact ? notice.short : notice.text}
    </button>
  );
}
