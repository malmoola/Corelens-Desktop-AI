/**
 * Export diagnostic bundle: the app's logs, crash reports, version and
 * system, and this computer's settings, in one .zip the person saves where
 * they choose. Corelens sends it nowhere.
 *
 * Pressing the button prepares the bundle in Rust, where every file has
 * already passed the redaction, and lists what it holds and what was
 * taken out before anything is written. Save asks where, and writes the
 * bundle that was shown.
 */
import { useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, type DiagnosticBundleFile, type DiagnosticBundlePreview } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { problemWhy } from '../lib/problem';

/** A size as a person reads it. */
export function bundleSize(bytes: number): string {
  if (bytes >= 1_048_576) return `${(bytes / 1_048_576).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return t('bundle.bytes', { count: bytes });
}

/** What was taken out of one file, in a few words. */
function removedFrom(f: DiagnosticBundleFile): string {
  const parts: string[] = [];
  if (f.removed > 0) parts.push(t('bundle.secrets', { count: f.removed }));
  if (f.masked > 0) parts.push(t('bundle.addresses', { count: f.masked }));
  if (f.homes > 0) parts.push(t('bundle.homes', { count: f.homes }));
  if (f.withheldLines > 0) parts.push(t('bundle.lines', { count: f.withheldLines }));
  return parts.length ? parts.join(', ') : t('bundle.nothingRemoved');
}

type Step =
  | { at: 'preparing' }
  | { at: 'ready'; preview: DiagnosticBundlePreview }
  | { at: 'saving'; preview: DiagnosticBundlePreview }
  | { at: 'saved'; path: string }
  | { at: 'failed'; why: string; preview?: DiagnosticBundlePreview };

function BundleDialog({ preparing, onClose }: { preparing: Promise<DiagnosticBundlePreview>; onClose: () => void }) {
  const [step, setStep] = useState<Step>({ at: 'preparing' });

  // Prepared once, by the press that opened this: an effect can run twice.
  useEffect(() => {
    let live = true;
    preparing
      .then((preview) => { if (live) setStep({ at: 'ready', preview }); })
      .catch((e: unknown) => { if (live) setStep({ at: 'failed', why: problemWhy(e) }); });
    return () => { live = false; };
  }, [preparing]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.stopPropagation();
      onClose();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [onClose]);

  const save = async (preview: DiagnosticBundlePreview) => {
    setStep({ at: 'saving', preview });
    try {
      // Always the dialog: the person picks where this goes, every time.
      const target = await ipc.pickExportTarget(preview.suggestedName, null);
      if (!target) {
        setStep({ at: 'ready', preview });
        return;
      }
      const saved = await ipc.diagnosticBundleSave(target.token, preview.id);
      setStep({ at: 'saved', path: saved.path });
    } catch (e) {
      setStep({ at: 'failed', why: problemWhy(e), preview });
    }
  };

  const preview = step.at === 'ready' || step.at === 'saving' ? step.preview : step.at === 'failed' ? step.preview : undefined;

  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-bundle" role="dialog" aria-modal="true" aria-label={t('bundle.title')} data-region="diagnostic-bundle">
        <h2>{t('bundle.title')}</h2>
        <p>{t('bundle.lead')}</p>
        {step.at === 'preparing' && <p role="status" data-hint="bundle-preparing">{t('bundle.preparing')}</p>}
        {preview && step.at !== 'saved' && (
          <>
            <table className="cv-table cv-bundle-files" data-region="bundle-files">
              <thead>
                <tr><th>{t('bundle.file')}</th><th>{t('bundle.size')}</th><th>{t('bundle.removedColumn')}</th></tr>
              </thead>
              <tbody>
                {preview.files.map((f) => (
                  <tr key={f.name} data-file={f.name}>
                    <td className="cv-mono">{f.name}</td>
                    <td data-bytes={f.bytes}>{bundleSize(f.bytes)}</td>
                    <td>{removedFrom(f)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
            <p data-hint="bundle-total">{t('bundle.total', { count: preview.files.length, size: bundleSize(preview.totalBytes) })}</p>
            {preview.leftOut.length > 0 && (
              <details className="cv-bundle-leftout" data-region="bundle-left-out">
                <summary>{t('bundle.leftOut')}</summary>
                <ul>{preview.leftOut.map((l) => <li key={l}>{l}</li>)}</ul>
              </details>
            )}
          </>
        )}
        {step.at === 'saved' && <p role="status" data-hint="bundle-saved">{t('bundle.saved', { path: step.path })}</p>}
        {step.at === 'failed' && <p role="alert" className="cv-bundle-problem" data-hint="bundle-failed">{t('bundle.failed', { why: step.why })}</p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" data-action="bundle-close" autoFocus onClick={onClose}>
            {step.at === 'saved' ? t('bundle.close') : t('bundle.cancel')}
          </button>
          {step.at !== 'saved' && (
            <button type="button" className="cv-btn cv-btn-start" data-action="bundle-save"
              disabled={!preview || step.at === 'saving'}
              onClick={() => { if (preview) void save(preview); }}>
              {t('bundle.save')}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

/** The button that opens it, wherever it is offered. */
export function DiagnosticBundleButton({ className = 'cv-btn' }: { className?: string }) {
  const [preparing, setPreparing] = useState<Promise<DiagnosticBundlePreview> | null>(null);
  const open = () => {
    const p = ipc.diagnosticBundlePreview();
    // Handled by the dialog; this only keeps an early failure from being
    // reported as unhandled before it has subscribed.
    p.catch(() => {});
    setPreparing(p);
  };
  return (
    <>
      <button type="button" className={className} data-action="export-diagnostic-bundle" onClick={open}>
        {t('bundle.export')}
      </button>
      {preparing && <BundleDialog preparing={preparing} onClose={() => setPreparing(null)} />}
    </>
  );
}
