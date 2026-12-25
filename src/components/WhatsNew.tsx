/**
 * "What's new": this version's release notes, offered once after an update.
 *
 * The notes are `docs/RELEASE-NOTES.md`, shipped with the page and read
 * from it only when they are to be offered, so nothing is fetched from
 * elsewhere to show them. Whether to offer them is decided from the
 * stored `lastSeenVersion` (see `lib/whatsNew.ts`), and the running version
 * is stored as soon as they are offered, so they are offered once.
 */
import { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';

import { t } from '../i18n';
import { ipc, isDesktop } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { decideWhatsNew, releaseNoteBlocks, releaseNotesFor, type ReleaseNotesSection } from '../lib/whatsNew';
import { loadReleaseNotes } from '../lib/onDemand';
import { Blocks } from './HelpScreen';
import { problemWhy } from '../lib/problem';

export interface WhatsNewOffer {
  section: ReleaseNotesSection;
}

/** The installed version's notes, read again whenever they are asked for:
 *  the version from the application, the notes from those shipped with
 *  the page. Null where the notes have no section for it. */
export async function installedNotes(): Promise<{ version: string; offer: WhatsNewOffer | null }> {
  const info = await ipc.appInfo();
  const version = typeof info?.version === 'string' ? info.version : '';
  const section = releaseNotesFor(await loadReleaseNotes(), version);
  return { version, offer: section && section.body ? { section } : null };
}

/**
 * Release notes, offered in Help, About and Settings: opens What's new on
 * the installed version's notes, as after an update, as often as wanted.
 */
export function ReleaseNotesButton({ className = 'cv-btn' }: { className?: string }) {
  const [offer, setOffer] = useState<WhatsNewOffer | null>(null);
  const [missing, setMissing] = useState<string | null>(null);
  // Drawn in the application's own element, where the theme's classes
  // are, and not inside the header or dialog the button sits in.
  const [host, setHost] = useState<Element | null>(null);
  const open = (e: React.MouseEvent<HTMLButtonElement>) => {
    const el = e.currentTarget;
    setHost(el.closest('.cv-app') ?? el.ownerDocument.body);
    setMissing(null);
    void installedNotes().then(
      (got) => {
        if (got.offer) setOffer(got.offer);
        else setMissing(t('whatsNew.missing', { version: got.version }));
      },
      (e: unknown) => setMissing(t('whatsNew.unreadable', { why: problemWhy(e) })),
    );
  };
  return (
    <>
      <button type="button" className={className} data-action="release-notes" onClick={open}>
        {t('whatsNew.again')}
      </button>
      {missing && <span className="cv-help" role="status" data-hint="release-notes-missing">{missing}</span>}
      {/* Over the whole window, whatever the button sits in. */}
      {offer && host && createPortal(<WhatsNew offer={offer} onClose={() => setOffer(null)} />, host)}
    </>
  );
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
  const section = releaseNotesFor(await loadReleaseNotes(), running);
  if (!section || !section.body) return null;
  return { section };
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
        role="dialog"
        aria-modal="true"
        aria-label={title}
      >
        <h2>{title}</h2>
        {offer.section.date && <p className="cv-help">{t('whatsNew.date', { date: offer.section.date })}</p>}
        <div className="cv-help-body cv-whats-new-notes" data-region="whats-new-notes">
          <Blocks blocks={blocks} />
        </div>
        <p className="cv-help" data-hint="whats-new-updates">
          {t('whatsNew.updates')}
        </p>
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn cv-btn-primary" data-action="whats-new-close" data-escape onClick={onClose} ref={close}>
            {t('whatsNew.close')}
          </button>
        </div>
      </div>
    </div>
  );
}
