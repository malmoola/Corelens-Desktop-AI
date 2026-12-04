/**
 * "What's new": this version's release notes, offered once after an update.
 *
 * The notes are compiled into the page from `docs/RELEASE-NOTES.md`, so
 * nothing is fetched to show them. Whether to offer them is decided from the
 * stored `lastSeenVersion` (see `lib/whatsNew.ts`), and the running version
 * is stored as soon as they are offered, so they are offered once.
 */
import { useEffect, useMemo, useRef } from 'react';

import { t } from '../i18n';
import { ipc, isDesktop } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { decideWhatsNew, releaseNoteBlocks, releaseNotesFor, type ReleaseNotesSection } from '../lib/whatsNew';
import { Blocks } from './HelpScreen';
import notes from '../../docs/RELEASE-NOTES.md?raw';

export interface WhatsNewOffer {
  section: ReleaseNotesSection;
  /** The App Store keeps its copy up to date; that copy says nothing about
   *  Corelens's own update check. */
  edition: 'direct' | 'store';
}

/** Decides at start, keeps the running version, and returns the notes to
 *  offer, or null. Reads and writes one setting; sends nothing elsewhere. */
export async function offerWhatsNew(): Promise<WhatsNewOffer | null> {
  if (!isDesktop) return null;
  const [info, stored] = await Promise.all([ipc.appInfo(), ipc.getSettings()]);
  // A backend that answers without a version decides nothing.
  const running = typeof info?.version === 'string' ? info.version : '';
  const lastSeen = typeof stored?.lastSeenVersion === 'string' ? stored.lastSeenVersion : undefined;
  const decision = decideWhatsNew(lastSeen, running);
  if (decision.record) await ipc.setSetting('lastSeenVersion', running);
  if (!decision.show) return null;
  const section = releaseNotesFor(notes, running);
  if (!section || !section.body) return null;
  return { section, edition: info.edition === 'store' ? 'store' : 'direct' };
}

export function WhatsNew({ offer, onClose }: { offer: WhatsNewOffer; onClose: () => void }) {
  const blocks = useMemo(() => releaseNoteBlocks(offer.section), [offer]);
  const title = t('whatsNew.title', { version: offer.section.version });
  // The keyboard starts on Close, and the notes are read from their top:
  // focusing the button must not scroll the dialog down to it.
  const close = useRef<HTMLButtonElement>(null);
  useEffect(() => close.current?.focus({ preventScroll: true }), []);
  return (
    <div className="cv-modal-backdrop" onClick={onClose} role="presentation">
      <div
        ref={keepKeyboardIn}
        className="cv-modal cv-whats-new"
        data-region="whats-new"
        onClick={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            onClose();
          }
        }}
        role="dialog"
        aria-modal="true"
        aria-label={title}
      >
        <h2>{title}</h2>
        {offer.section.date && <p className="cv-help">{t('whatsNew.date', { date: offer.section.date })}</p>}
        <div className="cv-help-body cv-whats-new-notes" data-region="whats-new-notes">
          <Blocks blocks={blocks} />
        </div>
        {offer.edition === 'direct' && (
          <p className="cv-help" data-hint="whats-new-updates">
            {t('whatsNew.updates')}
          </p>
        )}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn cv-btn-primary" data-action="whats-new-close" onClick={onClose} ref={close}>
            {t('whatsNew.close')}
          </button>
        </div>
      </div>
    </div>
  );
}
