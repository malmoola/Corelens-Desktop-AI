import { useTimes } from './useTimes';
import { useEffect, useState } from 'react';
import { ManagedNote, useAdminPolicy } from './AdminPolicy';

import { useStore, type CopyAnswer } from '../state/store';
import { isDesktop, type SharedEntry } from '../lib/ipc';
import { heldBy } from '../lib/sharedProjects';
import { t } from '../i18n';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { readStamp } from '../lib/workspaces';
import { ImportWorkspaceDialog } from './Workspaces';
import { useSettingsSection } from './settingsSection';
import { problemText } from '../lib/problem';

/**
 * The company folder: where a team keeps its projects so every engineer's
 * machine opens the same ones. A SharePoint library synced through
 * OneDrive, a mapped drive, a Git checkout — any folder each machine sees.
 *
 * The start screen lists what is in it; Settings → Application chooses it.
 * The folder is this computer's preference. Which projects are kept there
 * is each project's own choice, made under its Settings → Folders.
 */
export function SharedProjectsSection() {
  const when = useTimes().when;
  const folder = useStore((s) => s.settings.sharedProjectsFolder);
  const entries = useStore((s) => s.sharedProjects);
  const unread = useStore((s) => s.sharedProblem);
  const projects = useStore((s) => s.projects);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  // A project not on this machine yet, waiting for the person to choose
  // the workspace it joins.
  const [asking, setAsking] = useState<SharedEntry | null>(null);
  useEffect(() => {
    void useStore.getState().refreshSharedProjects();
  }, [folder]);
  if (!isDesktop) return null;

  const act = (what: string, run: () => Promise<unknown>) => {
    setProblem(null);
    setBusy(what);
    void run()
      .catch((e: unknown) => setProblem(problemText(e)))
      .finally(() => setBusy(null));
  };
  const onThisMachine = new Set(projects.map((p) => p.id));

  return (
    <section className="cv-welcome-section cv-shared" data-region="shared-projects">
      <div className="cv-pfolder-head">
        <h2>{t('shared.title')}</h2>
        <span className="cv-folder-actions">
          <button type="button" className="cv-btn cv-btn-small" disabled={busy !== null}
            onClick={() => act('choose', () => useStore.getState().chooseSharedFolder())}>
            {folder ? t('shared.change') : t('shared.choose')}
          </button>
          {folder && (
            <>
              <button type="button" className="cv-btn cv-btn-small" disabled={busy !== null}
                onClick={() => act('refresh', () => useStore.getState().refreshSharedProjects())}>
                {t('shared.refresh')}
              </button>
              <button type="button" className="cv-btn cv-btn-small" disabled={busy !== null}
                onClick={() => act('clear', () => useStore.getState().clearSharedFolder())}>
                {t('shared.stopUsing')}
              </button>
            </>
          )}
        </span>
      </div>
      {folder ? (
        <code className="cv-folder-path" data-region="shared-folder">{folder}</code>
      ) : (
        <p className="cv-help">{t('shared.unset')}</p>
      )}
      {folder && unread && <p className="cv-error" data-region="shared-unread">{t('shared.unreadable', { why: unread })}</p>}
      {folder && !unread && entries.length === 0 && <p className="cv-help">{t('shared.empty')}</p>}
      {folder && entries.length > 0 && (
        <ul className="cv-shared-list">
          {entries.map((e) => {
            const here = onThisMachine.has(e.id);
            const held = heldBy(e.lock, when);
            return (
              <li key={e.id} className="cv-shared-row" data-shared={e.id}>
                <span className="cv-shared-text">
                  <span className="cv-project-title">{e.name}</span>
                  <span className="cv-project-meta">
                    {[e.customer, e.site, e.ticket].filter(Boolean).join(' · ') || t('shared.noMetadata')}
                    {' · '}{t('shared.saved', { when: when(e.updatedAt) })}
                    {here && <> · {t('shared.onThisMachine')}</>}
                  </span>
                  {held && <span className="cv-help cv-shared-held" data-region="shared-held">{held}</span>}
                </span>
                <button type="button" className="cv-btn cv-btn-small" disabled={busy !== null}
                  onClick={() => {
                    if (here) {
                      act(e.id, () => useStore.getState().openSharedProject(e));
                      return;
                    }
                    setProblem(null);
                    setAsking(e);
                  }}>
                  {here ? t('shared.open') : t('shared.openFromFolder')}
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {problem && <p className="cv-error" data-region="shared-problem">{problem}</p>}
      {asking && (
        <ImportWorkspaceDialog projectName={asking.name} stamp={readStamp(asking.workspace)}
          onCancel={() => setAsking(null)}
          bring={async (target) => {
            await useStore.getState().openSharedProject(asking, target);
            setAsking(null);
          }} />
      )}
    </section>
  );
}

/** Settings → Application: the company folder, chosen once. */
export function SharedSettings() {
  const section = useSettingsSection();
  const folder = useStore((s) => s.settings.sharedProjectsFolder);
  const managedOff = !!useAdminPolicy()?.sharedProjectsOff;
  const [problem, setProblem] = useState<string | null>(null);
  const act = (run: () => Promise<unknown>) => {
    setProblem(null);
    void run().catch((e: unknown) => setProblem(problemText(e)));
  };
  return (
    <section {...section('shared')} className="cv-settings-block" data-region="shared-settings">
      <h2>{t('settings.section.shared')}</h2>
      {!isDesktop ? (
        <p className="cv-help">{t('shared.needsApp')}</p>
      ) : (
        <div className="cv-folder-row">
          <div className="cv-folder-head">
            <span className="cv-folder-title">{t('shared.folderTitle')}</span>
            <span className="cv-folder-actions">
              <button type="button" className="cv-btn cv-btn-small" data-action="shared-choose" disabled={managedOff} onClick={() => act(() => useStore.getState().chooseSharedFolder())}>
                {folder ? t('shared.change') : t('shared.choose')}
              </button>
              <ManagedNote policyKey="sharedProjects" />
              {folder && (
                <button type="button" className="cv-btn cv-btn-small" onClick={() => act(() => useStore.getState().clearSharedFolder())}>
                  {t('shared.stopUsing')}
                </button>
              )}
            </span>
          </div>
          <code className={folder ? 'cv-folder-path' : 'cv-folder-path is-unset'}>{folder ?? t('shared.notChosen')}</code>
          <p className="cv-help">{t('shared.settingsHelp')}</p>
          <p className="cv-help">{t('shared.whatTravels')}</p>
          {problem && <p className="cv-error cv-folder-problem">{problem}</p>}
        </div>
      )}
    </section>
  );
}

/** The banner inside a kept project while somebody else has it open. */
export function SharedNotice() {
  const notice = useStore((s) => s.sharedNotice);
  if (!notice) return null;
  return (
    <div className="cv-shared-notice" role="status" aria-live="polite" data-region="shared-notice">
      {notice}
    </div>
  );
}

/**
 * Which of a kept project's two copies to use, asked when both have been
 * changed since they last matched: this computer's and the one in the
 * shared folder. Neither is picked by its clock, and the one not chosen is
 * kept as a project of its own. The first button, with the keyboard on it
 * and pressed by Escape, chooses neither and changes nothing: the question
 * can come up under somebody's typing, and a colleague may have to be asked
 * first.
 */
export function CopyQuestion() {
  const when = useTimes().when;
  const q = useStore((s) => s.copyQuestion);
  if (!q) return null;
  const answer = (use: CopyAnswer) => useStore.getState().answerCopyQuestion(use);
  const saving = q.kind === 'saving';
  const later = saving ? 'shared.copyQuestion.notNow' : q.kind === 'keeping' ? 'shared.copyQuestion.doNotKeep' : 'shared.copyQuestion.doNotOpen';
  const theirs = q.savedBy
    ? t('shared.copyQuestion.savedBy', { when: when(q.sharedAt), who: q.savedBy })
    : q.by
      ? t('shared.copyQuestion.sharedBy', { when: when(q.sharedAt), who: q.by })
      : t('shared.copyQuestion.shared', { when: when(q.sharedAt) });
  return (
    <div className="cv-modal-backdrop" role="presentation" data-region="copy-question">
      <div ref={keepKeyboardIn} className="cv-modal" role="dialog" aria-modal="true" aria-label={t('shared.copyQuestion.title', { name: q.name })}>
        <h2>{t('shared.copyQuestion.title', { name: q.name })}</h2>
        <p>{t(saving ? 'shared.copyQuestion.bodySaving' : 'shared.copyQuestion.body')}</p>
        <ul className="cv-copy-question-list">
          <li>{t('shared.copyQuestion.local', { when: when(q.localAt) })}</li>
          <li>
            {theirs}
            {q.sharedName && <>. {t('shared.copyQuestion.named', { name: q.sharedName })}</>}
            {q.savedBy && q.by && q.by !== q.savedBy && <>. {t('shared.copyQuestion.openNow', { who: q.by })}</>}
          </li>
        </ul>
        <p>{t('shared.copyQuestion.kept')}</p>
        {saving && <p>{t('shared.copyQuestion.notNowHelp')}</p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" data-action="copy-later" data-escape autoFocus onClick={() => answer('later')}>
            {t(later)}
          </button>
          <button type="button" className="cv-btn" onClick={() => answer('shared')}>
            {t('shared.copyQuestion.useShared')}
          </button>
          <button type="button" className="cv-btn" onClick={() => answer('local')}>
            {t('shared.copyQuestion.useLocal')}
          </button>
        </div>
      </div>
    </div>
  );
}

/**
 * A colleague has saved this project in the shared folder since this
 * machine last read it, and it has not been said which of the two copies to
 * use: what is saved here stays on this computer. Stands until it is.
 */
export function SharedAhead() {
  const when = useTimes().when;
  const ahead = useStore((s) => s.sharedAhead);
  if (!ahead) return null;
  return (
    <div className="cv-recovery" role="alert" data-region="shared-ahead">
      <span>{ahead.by ? t('shared.ahead.textBy', { who: ahead.by, when: when(ahead.at) }) : t('shared.ahead.text', { when: when(ahead.at) })}</span>
      <button type="button" className="cv-btn cv-btn-small" onClick={() => void useStore.getState().askSharedAhead()}>
        {t('shared.ahead.choose')}
      </button>
    </div>
  );
}

/**
 * A save that was refused: the project as stored is not the one this
 * window last read, another window of the application having saved it
 * since. What is in this window is not saved until one of the two is
 * chosen; neither loses work.
 */
export function SaveConflict() {
  const when = useTimes().when;
  const conflict = useStore((s) => s.saveConflict);
  const [busy, setBusy] = useState(false);
  if (!conflict) return null;
  const resolve = (keep: 'mine' | 'theirs') => {
    setBusy(true);
    void useStore
      .getState()
      .resolveSaveConflict(keep)
      .catch((err: unknown) => useStore.getState().setStatusMessage(problemText(err)))
      .finally(() => setBusy(false));
  };
  return (
    <div className="cv-recovery" role="alert" data-region="save-conflict">
      <span>{t('shared.saveConflict.text', { when: when(conflict.theirs) })}</span>
      <button type="button" className="cv-btn cv-btn-small" disabled={busy} onClick={() => resolve('mine')} title={t('shared.saveConflict.mineHelp')}>
        {t('shared.saveConflict.mine')}
      </button>
      <button type="button" className="cv-btn cv-btn-small" disabled={busy} onClick={() => resolve('theirs')} title={t('shared.saveConflict.theirsHelp')}>
        {t('shared.saveConflict.theirs')}
      </button>
    </div>
  );
}
