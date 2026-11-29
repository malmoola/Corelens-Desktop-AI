/**
 * What the application has to say, where the dock is not there to say it.
 *
 * Results and refusals are reported in one line: a login that is missing, a
 * check that could not start, an export that failed, a project that was not
 * saved. That line was drawn inside the open dock and nowhere else. With a
 * full screen in front (the register, a tool, the guide) the dock is not
 * drawn at all, and what was reported was reported to nobody: a button
 * looked enabled and did nothing. Here it is drawn along the bottom of the
 * window for those screens. The folded dock carries it in its own strip, and
 * the open dock as before, so there is one of it on screen at a time.
 */
import { t } from '../i18n';
import { useStore } from '../state/store';

export function StatusLine() {
  const message = useStore((s) => s.statusMessage);
  const full = useStore((s) => s.registerOpen || s.helpOpen || s.toolsOpen);
  const detached = useStore((s) => s.dockDetached);
  // In a window of its own the dock is always drawn, and says it there.
  if (!message || !full || detached) return null;
  return (
    <div className="cv-panel-message is-afloat" role="status" aria-live="polite">
      {/* On the left: the window's bottom right corner is the Ask AI button's. */}
      <button type="button" className="cv-icon-btn" aria-label={t('status.dismiss')} title={t('status.dismiss')}
        onClick={() => useStore.getState().setStatusMessage(null)}>
        ×
      </button>
      <span>{message}</span>
    </div>
  );
}
