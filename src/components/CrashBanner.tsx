/**
 * The crash report offered at the next start, and the problem report made
 * on demand from Help.
 *
 * A crash leaves a report on this computer (written by the panic hook in
 * Rust). At the next start a banner says so, once per report, with View,
 * Copy for an email, Save as… and Delete. Nothing is uploaded: a report
 * leaves only when the person copies or saves it and passes it on.
 *
 * Whatever leaves is shown first. Copy and Save act on the text the viewer
 * is showing, prepared in Rust with every secret already removed, and with
 * the mask on (as it starts) with addresses, MAC addresses and the open
 * project's device names replaced by placeholders. The banner's own Copy
 * and Save open the viewer rather than acting unseen.
 */
import { useTimes } from './useTimes';
import { useEffect, useRef, useState } from 'react';
import { create } from 'zustand';

import { t } from '../i18n';
import { ipc, type PendingCrash, type TextReport } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { allNodes } from '../lib/pages';
import { useStore } from '../state/store';
import type { DeviceNodeData } from '../types/domain';
import { problemText, problemWhy } from '../lib/problem';

/** What the person pressed to open the viewer. */
type Intent = 'view' | 'copy' | 'save';

/** The names the mask replaces: every device's label and host name in the
 *  open project, or null when no project is open. */
export function openProjectDeviceNames(): string[] | null {
  const s = useStore.getState();
  if (!s.meta) return null;
  const out = new Set<string>();
  for (const n of allNodes(s.doc)) {
    const d = n.data as Partial<DeviceNodeData> | undefined;
    if (typeof d?.deviceType !== 'string') continue;
    for (const v of [d.label, d.hostname]) {
      if (typeof v === 'string' && v.trim()) out.add(v.trim());
    }
  }
  return [...out];
}

const why = problemWhy;

/** What was masked, in a few words. */
function maskedSummary(r: TextReport): string {
  const parts: string[] = [];
  if (r.maskCounts.addresses > 0) parts.push(t('textReport.addresses', { count: r.maskCounts.addresses }));
  if (r.maskCounts.macs > 0) parts.push(t('textReport.macs', { count: r.maskCounts.macs }));
  if (r.maskCounts.names > 0) parts.push(t('textReport.names', { count: r.maskCounts.names }));
  return parts.length ? t('textReport.masked', { what: parts.join(', ') }) : t('textReport.nothingMasked');
}

type Source = { kind: 'crash'; name: string } | { kind: 'problem' };

/**
 * The report as it will be passed on, with the mask and the three ways out
 * of it. `onHandled` is told when the report was copied or saved.
 */
export function ReportViewer({ source, intent = 'view', onClose, onHandled, onDelete }: {
  source: Source;
  intent?: Intent;
  onClose: () => void;
  onHandled?: () => void;
  onDelete?: () => void;
}) {
  const [mask, setMask] = useState(true);
  const [report, setReport] = useState<TextReport | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(intent === 'copy' ? t('textReport.copyFirst') : intent === 'save' ? t('textReport.saveFirst') : null);
  const [busy, setBusy] = useState(false);
  const [names] = useState(openProjectDeviceNames);
  const asked = useRef(0);
  // The button the banner was pressed for takes the keyboard once there is
  // something to act on; it is disabled until then and cannot hold focus.
  const primed = useRef<HTMLButtonElement>(null);
  const focused = useRef(false);
  const crashName = source.kind === 'crash' ? source.name : null;

  // Prepared again whenever the mask is turned on or off; the latest answer wins.
  useEffect(() => {
    const n = ++asked.current;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
    setReport(null);
    setProblem(null);
    const preparing = crashName !== null
      ? ipc.crashReportPreview(crashName, mask, names ?? [])
      : ipc.problemReportPreview(mask, names ?? []);
    preparing
      .then((r) => { if (asked.current === n) setReport(r); })
      .catch((e: unknown) => { if (asked.current === n) setProblem(t('textReport.failed', { why: why(e) })); });
  }, [crashName, mask, names]);

  useEffect(() => {
    if (!report || focused.current || intent === 'view') return;
    focused.current = true;
    primed.current?.focus();
  }, [report, intent]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.stopPropagation();
      onClose();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [onClose]);

  const copy = async () => {
    if (!report) return;
    setProblem(null);
    try {
      if (!navigator.clipboard) throw new Error('the clipboard is not available here');
      await navigator.clipboard.writeText(report.text);
      setNote(t('textReport.copied'));
      onHandled?.();
    } catch (e) {
      setNote(null);
      setProblem(t('textReport.copyFailed', { why: why(e) }));
    }
  };

  const save = async () => {
    if (!report) return;
    setBusy(true);
    setProblem(null);
    try {
      // Always the dialog: the person picks where this goes, every time.
      const target = await ipc.pickExportTarget(report.suggestedName, null);
      if (!target) return;
      const saved = await ipc.textReportSave(target.token, report.id);
      setNote(t('textReport.saved', { path: saved.path }));
      onHandled?.();
    } catch (e) {
      setProblem(t('textReport.failed', { why: why(e) }));
    } finally {
      setBusy(false);
    }
  };

  const title = source.kind === 'crash' ? t('textReport.crashTitle') : t('textReport.problemTitle');
  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-report" role="dialog" aria-modal="true" aria-label={title}
        data-region="report-viewer" data-kind={source.kind}>
        <h2>{title}</h2>
        {source.kind === 'problem' && <p className="cv-help">{t('textReport.problemLead')}</p>}
        <p className="cv-help">{t('textReport.lead')}</p>
        <label className="cv-check" title={t('textReport.maskHint')}>
          <input type="checkbox" data-field="report-mask" checked={mask} onChange={(e) => setMask(e.target.checked)} />
          {t('textReport.mask')}
        </label>
        {mask && names === null && <p className="cv-help" data-hint="report-no-project">{t('textReport.noProject')}</p>}
        {!mask && <p className="cv-report-warning" data-hint="report-mask-off">{t('textReport.maskOff')}</p>}
        {!report && !problem && <p role="status" data-hint="report-preparing">{t('textReport.preparing')}</p>}
        {report && (
          <>
            <p className="cv-help" data-hint="report-taken-out">
              {report.masked && <span data-hint="report-masked">{maskedSummary(report)} </span>}
              {report.removed > 0 && <span>{t('textReport.secrets', { count: report.removed })} </span>}
              {report.withheldLines > 0 && <span>{t('textReport.withheld', { count: report.withheldLines })}</span>}
            </p>
            <pre className="cv-report-text" data-region="report-text" tabIndex={0} aria-label={t('textReport.text')}>{report.text}</pre>
          </>
        )}
        {note && <p role="status" data-hint="report-note">{note}</p>}
        {problem && <p role="alert" className="cv-report-problem" data-hint="report-failed">{problem}</p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" data-action="report-close" autoFocus={intent === 'view'} onClick={onClose}>
            {t('textReport.close')}
          </button>
          {onDelete && (
            <button type="button" className="cv-btn" data-action="report-delete" disabled={busy} onClick={onDelete}>
              {t('textReport.delete')}
            </button>
          )}
          <button type="button" className="cv-btn" data-action="report-save" ref={intent === 'save' ? primed : undefined}
            disabled={!report || busy} onClick={() => void save()}>
            {t('textReport.save')}
          </button>
          <button type="button" className="cv-btn cv-btn-start" data-action="report-copy" ref={intent === 'copy' ? primed : undefined}
            disabled={!report || busy} onClick={() => void copy()}>
            {t('textReport.copy')}
          </button>
        </div>
      </div>
    </div>
  );
}

// ------------------------------------------------------------ the banner

interface CrashState {
  pending: PendingCrash | null;
  viewing: Intent | null;
  note: string | null;
  refresh: () => Promise<void>;
}

/** Kept outside the component: the start screen and a project each mount
 *  the banner, and opening a project must not bring a dismissed one back. */
const useCrash = create<CrashState>((set) => ({
  pending: null,
  viewing: null,
  note: null,
  refresh: async () => {
    try {
      set({ pending: await ipc.crashReportPending() });
    } catch {
      set({ pending: null });
    }
  },
}));

let askedAtStart = false;

/** Asked once, when the window opens. */
export function CrashBanner() {
  const times = useTimes();
  const { pending, viewing, note } = useCrash();

  useEffect(() => {
    if (askedAtStart) return;
    askedAtStart = true;
    void useCrash.getState().refresh();
  }, []);

  const act = async (what: () => Promise<void>, after?: string) => {
    try {
      await what();
      useCrash.setState({ viewing: null, note: after ?? null });
      await useCrash.getState().refresh();
    } catch (e) {
      useCrash.setState({ note: t('crash.banner.failed', { why: why(e) }) });
    }
  };

  if (!pending) {
    return note ? (
      <div className="cv-crash-banner" role="status" data-region="crash-banner-note">
        <span>{note}</span>
        <button type="button" className="cv-btn cv-btn-small" data-action="crash-note-close" onClick={() => useCrash.setState({ note: null })}>
          {t('textReport.close')}
        </button>
      </div>
    ) : null;
  }
  const name = pending.name;
  const open = (intent: Intent) => useCrash.setState({ viewing: intent, note: null });
  const remove = () => void act(() => ipc.crashReportDelete(name), t('crash.banner.deleted'));
  const when = pending.writtenMs > 0 ? times.when(pending.writtenMs, false) : name;

  return (
    <>
      <div className="cv-crash-banner" role="alert" data-region="crash-banner" data-report={name}>
        <div className="cv-crash-banner-text">
          <strong>{t('crash.banner.title')}</strong>
          <span>{t('crash.banner.body', { when })}</span>
          {pending.unseen > 1 && <span data-hint="crash-more">{t('crash.banner.more', { count: pending.unseen })}</span>}
          {note && <span role="status" className="cv-report-problem">{note}</span>}
        </div>
        <div className="cv-crash-banner-actions">
          <button type="button" className="cv-btn cv-btn-small" data-action="crash-view" onClick={() => open('view')}>{t('crash.banner.view')}</button>
          <button type="button" className="cv-btn cv-btn-small" data-action="crash-copy" onClick={() => open('copy')}>{t('crash.banner.copy')}</button>
          <button type="button" className="cv-btn cv-btn-small" data-action="crash-save" onClick={() => open('save')}>{t('crash.banner.save')}</button>
          <button type="button" className="cv-btn cv-btn-small" data-action="crash-delete" onClick={remove}>{t('crash.banner.delete')}</button>
          <button type="button" className="cv-btn cv-btn-small" data-action="crash-dismiss" aria-label={t('crash.banner.dismissLabel')}
            onClick={() => void act(() => ipc.crashReportDismiss(name))}>
            {t('crash.banner.dismiss')}
          </button>
        </div>
      </div>
      {viewing && (
        <ReportViewer
          key={name}
          source={{ kind: 'crash', name }}
          intent={viewing}
          // Closing after a copy or a save moves on: the report was handled.
          onClose={() => {
            useCrash.setState({ viewing: null });
            void useCrash.getState().refresh();
          }}
          onHandled={() => { void ipc.crashReportDismiss(name).catch(() => undefined); }}
          onDelete={remove}
        />
      )}
    </>
  );
}

// ------------------------------------------------------------ from Help

/** Help's "Make a problem report…". */
export function ProblemReportButton({ className = 'cv-btn' }: { className?: string }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" className={className} data-action="make-problem-report" onClick={() => setOpen(true)}>
        {t('textReport.make')}
      </button>
      {open && <ReportViewer source={{ kind: 'problem' }} onClose={() => setOpen(false)} />}
    </>
  );
}

/** Help's "Open the log folder", in the system's file manager. */
export function OpenLogFolderButton({ className = 'cv-btn' }: { className?: string }) {
  const open = () => {
    // Rust's refusal is a whole sentence (where the folder is, and why it
    // could not be shown); it is said once, as it is.
    ipc.openLogFolder().catch((e: unknown) => useStore.getState().setStatusMessage(problemText(e, t('textReport.openLogsFailed'))));
  };
  return (
    <button type="button" className={className} data-action="open-log-folder" onClick={open}>
      {t('textReport.openLogs')}
    </button>
  );
}
