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
import { useEffect, useRef, useState } from 'react';

import { t } from '../i18n';
import { ipc } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import type { Workspace } from '../lib/workspaces';
import { useStore } from '../state/store';
import { choiceReady, MadeNotLocalOnly, markLocalOnly, NEW_WORKSPACE, workspaceFor } from './Workspaces';

type Step = 'what' | 'data' | 'safe' | 'updates' | 'workspace';

export function Welcome() {
  const open = useStore((s) => s.welcomeOpen);
  const [at, setAt] = useState(0);
  const [dataDir, setDataDir] = useState<string | null>(null);
  const [store, setStore] = useState(false);
  const [updateCheck, setUpdateCheck] = useState(false);
  const [wsName, setWsName] = useState('');
  const [wsLocalOnly, setWsLocalOnly] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Read by the Escape handler, which is set up once per opening.
  const busyNow = useRef(false);
  // eslint-disable-next-line react-hooks/refs -- latest-value ref, read only by listeners and callbacks after render
  busyNow.current = busy;
  // A workspace this opening made that could not be marked local only:
  // until it is, Finish marks it instead of making another, whatever the
  // name field holds, and the name and the tick stay as they were.
  const [made, setMade] = useState<Workspace | null>(null);

  // Each opening starts at the beginning, with the update box unticked.
  useEffect(() => {
    if (!open) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- local state follows a prop or store value and is reset when it changes
    setAt(0);
    setUpdateCheck(false);
    setWsName('');
    setWsLocalOnly(false);
    setProblem(null);
    setBusy(false);
    setMade(null);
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

  // Escape is Skip, wherever the focus is, except while Finish is still at
  // work: closed then, its failure would be said to nobody.
  useEffect(() => {
    if (!open) return undefined;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.stopPropagation();
      if (busyNow.current) {
        e.preventDefault();
        return;
      }
      void useStore.getState().closeWelcome();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [open]);

  if (!open) return null;

  // The App Store keeps its own copy up to date, so it is not asked.
  const steps: Step[] = store ? ['what', 'data', 'safe', 'workspace'] : ['what', 'data', 'safe', 'updates', 'workspace'];
  const step = steps[Math.min(at, steps.length - 1)]!;
  const last = at >= steps.length - 1;
  const skip = () => void useStore.getState().closeWelcome();
  // A named workspace is made before the welcome closes, so a failure is
  // said here and nothing is lost; left empty, none is made.
  const finish = async () => {
    if (busy) return;
    const name = wsName.trim();
    if (made || name) {
      setBusy(true);
      busyNow.current = true;
      setProblem(null);
      try {
        if (made) {
          await markLocalOnly(made);
        } else {
          const choice = { id: NEW_WORKSPACE, newName: name, localOnly: wsLocalOnly };
          if (choiceReady(choice)) await workspaceFor(choice);
        }
        setMade(null);
      } catch (e) {
        if (e instanceof MadeNotLocalOnly) setMade(e.workspace);
        setProblem(e instanceof Error ? e.message : String(e));
        setBusy(false);
        busyNow.current = false;
        void useStore.getState().refreshProjects();
        return;
      }
      void useStore.getState().refreshProjects();
    }
    setBusy(false);
    busyNow.current = false;
    await useStore.getState().closeWelcome(!store && updateCheck);
  };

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

        {step === 'workspace' && (
          <>
            <h2>{t('welcome.workspaceTitle')}</h2>
            <p>{t('welcome.workspace')}</p>
            <label className="cv-field">
              <span className="cv-field-label">{t('workspaces.name')}</span>
              <input className="cv-input" data-field="welcome-workspace-name" maxLength={80} value={wsName}
                readOnly={busy || made !== null} onChange={(e) => setWsName(e.target.value)} />
            </label>
            <label className="cv-check">
              <input type="checkbox" data-field="welcome-workspace-local-only" checked={wsLocalOnly} disabled={!wsName.trim() || busy || made !== null}
                onChange={(e) => setWsLocalOnly(e.target.checked)} />
              {t('workspaces.localOnlyTick')}
            </label>
            <p className="cv-help">{t('welcome.workspaceOptional')}</p>
            {problem && <p className="cv-error" role="alert" data-region="welcome-workspace-problem">{problem}</p>}
          </>
        )}

        <div className="cv-modal-actions">
          {!last && (
            <button type="button" className="cv-btn cv-intro-skip" data-action="welcome-skip" onClick={skip}>
              {t('welcome.skip')}
            </button>
          )}
          {at > 0 && (
            <button type="button" className="cv-btn" data-action="welcome-back" disabled={busy} onClick={() => setAt(at - 1)}>
              {t('welcome.back')}
            </button>
          )}
          {last ? (
            <button type="button" className="cv-btn cv-btn-start" data-action="welcome-finish" autoFocus disabled={busy} onClick={() => void finish()}>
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
