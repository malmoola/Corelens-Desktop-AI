/**
 * A Meraki live-tool run the AI asked for, waiting for the engineer: which
 * device, what it runs (ping, ARP table, MAC table, cable test) and why.
 * Approving lets that one run start from the Dashboard; nothing in it
 * changes a configuration, and a cable test says that it drops the tested
 * ports' links while it runs.
 */
import { useEffect, useRef, useState } from 'react';

import { t } from '../i18n';
import { ipc, type MerakiLiveProposal } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { useStore } from '../state/store';
import { ChromeIcon } from './chromeIcons';

export function MerakiLiveApproval() {
  const projectId = useStore((s) => s.meta?.id ?? null);
  const [waiting, setWaiting] = useState<MerakiLiveProposal[]>([]);

  useEffect(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    void ipc.onMerakiLiveProposals(setWaiting).then((s) => {
      if (gone) s();
      else stop = s;
    });
    return () => {
      gone = true;
      stop?.();
    };
  }, []);

  useEffect(() => {
    void ipc.merakiLiveProposals().then(setWaiting).catch(() => {});
  }, [projectId]);

  const shown = waiting.find((p) => p.projectId === projectId);
  if (!shown) return null;
  return <Dialog key={shown.id} proposal={shown} />;
}

function Dialog({ proposal: p }: { proposal: MerakiLiveProposal }) {
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const box = useRef<HTMLDivElement | null>(null);

  const decide = async (approve: boolean) => {
    setBusy(true);
    setProblem(null);
    try {
      await ipc.merakiLiveDecide(p.id, approve, note.trim() || null);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
      void ipc.merakiLiveProposals().catch(() => {});
    } finally {
      setBusy(false);
    }
  };

  // Closing it is declining it: Escape answers no, and nothing runs. Only
  // while this dialog is the one on top, the last drawn over the window.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || busy || !box.current) return;
      const modals = document.querySelectorAll('.cv-modal');
      if (modals[modals.length - 1] !== box.current) return;
      e.preventDefault();
      e.stopPropagation();
      void decide(false);
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  });

  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={(el) => { box.current = el; keepKeyboardIn(el); }} className="cv-modal cv-change-dialog cv-investigation-dialog" role="dialog" aria-modal="true" aria-label={t('merakiLiveAsk.title')} data-region="meraki-live-approval" data-proposal={p.id}>
        <div className="cv-change-head">
          <h2>{t('merakiLiveAsk.title')}</h2>
        </div>
        <dl className="cv-investigation-facts">
          <dt>{t('merakiLiveAsk.device')}</dt>
          <dd className="cv-mono" data-field="meraki-live-serial">{p.serial}</dd>
          <dt>{t('merakiLiveAsk.what')}</dt>
          <dd data-field="meraki-live-what">{p.what}</dd>
          <dt>{t('merakiLiveAsk.why')}</dt>
          <dd data-field="meraki-live-why">{p.why}</dd>
          {p.askedBy && (<><dt>{t('merakiLiveAsk.askedBy')}</dt><dd>{p.askedBy}</dd></>)}
        </dl>
        <p className="cv-help"><ChromeIcon name="lock" size={12} /> {t('merakiLiveAsk.safe')}</p>
        {p.disruptive && <p className="cv-help cv-update-problem" role="note">{t('merakiLiveAsk.disruptive')}</p>}
        <label className="cv-field">
          <span>{t('merakiLiveAsk.note')}</span>
          <input className="cv-input" data-field="meraki-live-note" value={note} autoComplete="off" onChange={(e) => setNote(e.target.value)} />
        </label>
        {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn is-danger" data-action="meraki-live-decline" disabled={busy} onClick={() => void decide(false)}>
            {t('merakiLiveAsk.decline')}
          </button>
          <button type="button" className="cv-btn cv-btn-primary" data-action="meraki-live-approve" disabled={busy} onClick={() => void decide(true)}>
            {t('merakiLiveAsk.approve')}
          </button>
        </div>
      </div>
    </div>
  );
}
