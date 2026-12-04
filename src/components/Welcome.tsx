/**
 * The welcome: a few short steps shown once per install, and again from
 * Help or the start screen.
 *
 * It says what Corelens does, where its data is kept, what can leave the
 * computer and when, how logins are kept, that AI is off until agreed to,
 * and, in the copy that checks for updates itself, asks whether it should.
 * The update question is asked, never assumed: the box starts unticked and
 * only Finish with it ticked turns the check on. Skip, Finish and Escape all
 * mark the welcome seen, so it does not come back by itself.
 */
import { useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { useStore } from '../state/store';

type Step = 'what' | 'data' | 'safe' | 'updates';

export function Welcome() {
  const open = useStore((s) => s.welcomeOpen);
  const [at, setAt] = useState(0);
  const [dataDir, setDataDir] = useState<string | null>(null);
  const [store, setStore] = useState(false);
  const [updateCheck, setUpdateCheck] = useState(false);

  // Each opening starts at the beginning, with the update box unticked.
  useEffect(() => {
    if (!open) return;
    setAt(0);
    setUpdateCheck(false);
    let live = true;
    void ipc
      .appInfo()
      .then((info) => {
        if (!live) return;
        setDataDir(typeof info?.dataDir === 'string' && info.dataDir ? info.dataDir : null);
        setStore(info?.edition === 'store');
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [open]);

  // Escape is Skip, wherever the focus is.
  useEffect(() => {
    if (!open) return undefined;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.stopPropagation();
      void useStore.getState().closeWelcome();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [open]);

  if (!open) return null;

  // The App Store keeps its own copy up to date, so it is not asked.
  const steps: Step[] = store ? ['what', 'data', 'safe'] : ['what', 'data', 'safe', 'updates'];
  const step = steps[Math.min(at, steps.length - 1)]!;
  const last = at >= steps.length - 1;
  const skip = () => void useStore.getState().closeWelcome();
  const finish = () => void useStore.getState().closeWelcome(!store && updateCheck);

  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-intro" role="dialog" aria-modal="true"
        aria-label={t('welcome.label')} data-region="welcome" data-step={step}>
        <p className="cv-intro-step">{t('welcome.step', { at: at + 1, of: steps.length })}</p>

        {step === 'what' && (
          <>
            <h2>{t('welcome.whatTitle')}</h2>
            <p>{t('welcome.what')}</p>
            <p>{t('welcome.whatNoAccount')}</p>
          </>
        )}

        {step === 'data' && (
          <>
            <h2>{t('welcome.dataTitle')}</h2>
            {dataDir ? (
              <>
                <p>{t('welcome.dataWhere')}</p>
                <p className="cv-intro-path cv-mono" data-region="welcome-data-dir">{dataDir}</p>
              </>
            ) : (
              <p>{t('welcome.dataWhereUnknown')}</p>
            )}
            <p>{t('welcome.dataNothing')}</p>
            <ul className="cv-intro-list" data-region="welcome-sends">
              {!store && <li data-sends="update">{t('welcome.sendsUpdate')}</li>}
              <li data-sends="ai">{t('welcome.sendsAi')}</li>
              <li data-sends="meraki">{t('welcome.sendsMeraki')}</li>
              <li data-sends="devices">{t('welcome.sendsDevices')}</li>
            </ul>
          </>
        )}

        {step === 'safe' && (
          <>
            <h2>{t('welcome.safeTitle')}</h2>
            <p>{t('welcome.vault')}</p>
            <p>{t('welcome.ai')}</p>
          </>
        )}

        {step === 'updates' && (
          <>
            <h2>{t('welcome.updatesTitle')}</h2>
            <p>{t('welcome.updates')}</p>
            <label className="cv-check">
              <input type="checkbox" data-field="welcome-update-check" checked={updateCheck}
                onChange={(e) => setUpdateCheck(e.target.checked)} />
              {t('welcome.updatesTick')}
            </label>
            <p className="cv-help">{t('welcome.updatesOff')}</p>
          </>
        )}

        <div className="cv-modal-actions">
          {!last && (
            <button type="button" className="cv-btn cv-intro-skip" data-action="welcome-skip" onClick={skip}>
              {t('welcome.skip')}
            </button>
          )}
          {at > 0 && (
            <button type="button" className="cv-btn" data-action="welcome-back" onClick={() => setAt(at - 1)}>
              {t('welcome.back')}
            </button>
          )}
          {last ? (
            <button type="button" className="cv-btn cv-btn-start" data-action="welcome-finish" autoFocus onClick={finish}>
              {t('welcome.finish')}
            </button>
          ) : (
            <button type="button" className="cv-btn cv-btn-start" data-action="welcome-next" autoFocus onClick={() => setAt(at + 1)}>
              {t('welcome.next')}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
