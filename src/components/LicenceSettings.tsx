import { useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, isDesktop, type LicenceView } from '../lib/ipc';
import { licenceLoadFailure, licenceNotice, licenceReason, licenceSentence } from '../lib/licence';
import { useStore } from '../state/store';
import { useSettingsSection } from './settingsSection';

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
 * This computer's request code, which a licence for it is issued for: shown
 * to copy, or saved as a request file with a label. Nothing is sent; the
 * person sends it. Where the computer's identifier cannot be read, says so
 * and offers nothing.
 */
function LicenceRequest({ view }: { view: LicenceView }) {
  const [label, setLabel] = useState('');
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null);
  const code = view.requestCode ?? null;
  const copy = async () => {
    if (!code) return;
    setSaid(null);
    try {
      await navigator.clipboard.writeText(code);
      setSaid({ ok: true, text: t('licence.request.copied') });
    } catch (e) {
      setSaid({ ok: false, text: t('licence.request.copyFailed', { why: String(e) }) });
    }
  };
  const save = async () => {
    setBusy(true);
    setSaid(null);
    try {
      const path = await ipc.licenceSaveRequest(label.trim() || null);
      if (path) setSaid({ ok: true, text: t('licence.request.saved', { path }) });
    } catch (e) {
      setSaid({ ok: false, text: t('licence.request.saveFailed', { why: String(e) }) });
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="cv-licence-request" data-field="licence-request">
      <h3>{t('licence.request.title')}</h3>
      {code ? (
        <>
          <p className="cv-help">{t('licence.request.hint')}</p>
          <div className="cv-row">
            <code className="cv-mono cv-licence-code" data-field="licence-request-code">{code}</code>
            <button type="button" className="cv-btn" data-action="licence-request-copy" onClick={() => void copy()}>{t('licence.request.copy')}</button>
          </div>
          {isDesktop && (
            <div className="cv-row">
              <label className="cv-licence-label">
                {t('licence.request.label')}
                <input type="text" className="cv-input" data-field="licence-request-label" maxLength={80} value={label}
                  placeholder={t('licence.request.labelPlaceholder')} onChange={(e) => setLabel(e.target.value)} />
              </label>
              <button type="button" className="cv-btn" data-action="licence-request-save" disabled={busy} onClick={() => void save()}>
                {busy ? t('licence.request.saving') : t('licence.request.save')}
              </button>
            </div>
          )}
          <p className="cv-help">{t('licence.request.private')}</p>
        </>
      ) : view.machineProblem ? (
        <p className="cv-licence-state is-readOnly" data-field="licence-request-problem" role="alert">
          {t('licence.request.unreadable', { why: view.machineProblem })}
        </p>
      ) : null}
      {said && <p className={said.ok ? 'cv-help' : 'cv-licence-state is-readOnly'} role={said.ok ? 'status' : 'alert'} data-field="licence-request-said">{said.text}</p>}
    </div>
  );
}

/**
 * Settings → Licence: the state in a sentence, the licence's details, this
 * computer's request code, the button that loads a licence file, and what
 * read-only keeps and stops. Loading is never refused, whatever the state.
 */
export function LicenceSettings() {
  const section = useSettingsSection();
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
        void useStore.getState().setViewOnly(v.readOnly);
        setSaid({ ok: true, text: t('licence.loaded') });
      }
    } catch (e) {
      setSaid({ ok: false, text: t('licence.loadFailed', { why: licenceLoadFailure(e) }) });
    } finally {
      setBusy(false);
    }
  };
  const tone = view ? licenceNotice(view)?.tone : undefined;
  return (
    <section {...section('licence')} className="cv-settings-block" data-region="licence">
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
          {view.problem && (
            <p className="cv-help" data-field="licence-problem" data-kind={view.problemKind ?? undefined}>
              {t('licence.problem', { why: licenceReason(view.problemKind, view.problem, view.problemExpiry) })}
            </p>
          )}
          {view.clockBack && <p className="cv-help" data-field="licence-clock">{t('licence.clockBack')}</p>}
          {view.state !== 'notRequired' && <LicenceRequest view={view} />}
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

/** Settings → Licence, which is on the start screen: the project is closed first. */
async function openLicence(): Promise<void> {
  const s = useStore.getState();
  if (s.meta) {
    await s.closeProject();
    if (useStore.getState().meta) return;
  }
  useStore.getState().setAppSettings('licence');
}

/** Keeps the store's `viewOnly` with the licence, for the life of the window. */
export function useViewOnly(): void {
  const [view] = useLicence();
  const readOnly = view?.readOnly;
  useEffect(() => {
    if (typeof readOnly === 'boolean') void useStore.getState().setViewOnly(readOnly);
  }, [readOnly]);
}

/** Over an open project while it can only be looked at. */
export function ViewOnlyBanner() {
  const viewOnly = useStore((s) => s.viewOnly);
  if (!viewOnly) return null;
  return (
    <div className="cv-lan-banner" role="status" data-region="view-only-banner">
      <span>{t('licence.viewOnly.banner')}</span>
      <button type="button" className="cv-btn cv-btn-small" data-action="view-only-licence" onClick={() => void openLicence()}>
        {t('licence.viewOnly.open')}
      </button>
    </div>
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
  return (
    <button type="button" className={`cv-btn cv-licence-notice is-${notice.tone}`} data-action="licence-notice" data-tone={notice.tone}
      title={t('licence.notice.title', { text: notice.text })} onClick={() => void openLicence()}>
      {compact ? notice.short : notice.text}
    </button>
  );
}
