/**
 * Settings → Updates → Go back to the previous version.
 *
 * Nothing is asked of anyone until the button is pressed: one request to
 * the update address for the version before this one. What it finds is
 * shown with what going back does and a choice about the data: kept as it
 * is, or put back from the copy taken before this version first opened it,
 * with the data as it is now set aside in a file that is named before the
 * question is asked. Going back is asked once more in the window's own
 * dialog, and while it is under way nothing behind its notice can be used.
 * It can be called off there for as long as the installer is downloading,
 * which is as long as nothing has been changed.
 *
 * Below that, what is kept on this computer for it: the copy, with its date
 * and size, and any data set aside, each shown in its folder or deleted
 * when asked. Data set aside can be made the data again: that is done when
 * the application next starts, and can be called off until then. Every
 * refusal is said in the words the application gave.
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import { t } from '../i18n';
import { confirmInApp } from '../lib/ask';
import { ipc, isDesktop, type GoBackData, type GoBackStep, type KeptData, type PreviousCheck } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { formatTime } from '../lib/timeFormat';
import { useStore } from '../state/store';
import { ManagedNote, useAdminPolicy } from './AdminPolicy';
import { ShowInFolder } from './ShowInFolder';
import { problemWhy } from '../lib/problem';

const said = problemWhy;
const size = (bytes: number) => t('goBack.size', { mb: (bytes / 1_048_576).toFixed(1) });

type Asked =
  | { state: 'idle' | 'asking' }
  | { state: 'answered'; check: PreviousCheck }
  | { state: 'problem'; why: string };

export function GoBackSettings() {
  const policy = useAdminPolicy();
  const timeFormat = useStore((s) => s.settings.timeFormat);
  const when = (ms: number) => formatTime(ms, timeFormat, false);
  const [kept, setKept] = useState<KeptData | null>(null);
  const [asked, setAsked] = useState<Asked>({ state: 'idle' });
  const [choice, setChoice] = useState<GoBackData | null>(null);
  const [going, setGoing] = useState<GoBackStep | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);
  const [deleting, setDeleting] = useState(false);
  // Calling a going-back off: asked, and what was said when it could not be.
  const [callingOff, setCallingOff] = useState(false);
  const [callOffProblem, setCallOffProblem] = useState<string | null>(null);
  const calledOff = useRef(false);

  const readKept = useCallback(() => ipc.keptData().then(setKept).catch(() => {}), []);
  useEffect(() => {
    void readKept();
  }, [readKept]);

  const previous = asked.state === 'answered' ? asked.check.previous : null;
  const copy = kept?.copy ?? null;
  // The copy is put back only when this computer can do it and the version
  // gone back to can open it.
  const restoreRefused = kept ? (kept.restoreRefused ?? previous?.restoreRefused ?? null) : t('goBack.keptNone');
  const canKeep = !!previous && !previous.keepRefused;
  const canRestore = !!copy && !restoreRefused;
  // An earlier version that has no page for what is kept leaves the files
  // where they are: said before going back, with the folder they are in.
  const keptThere = previous && previous.listsWhatIsKept === false && kept ? { version: previous.version, folder: kept.folder } : null;
  // Keeping the data is what is chosen unless the person chooses otherwise;
  // putting the copy back is never chosen for them.
  const chosen: GoBackData | null = choice ?? (canKeep ? 'keep' : null);
  const mayGo = (chosen === 'keep' && canKeep) || (chosen === 'restore' && canRestore);

  const ask = async () => {
    setAsked({ state: 'asking' });
    setProblem(null);
    setChoice(null);
    try {
      const check = await ipc.previousVersionCheck();
      // What is kept comes with the answer: the choice is made of both.
      if (check.kept && Array.isArray(check.kept.setAside)) setKept(check.kept);
      setAsked({ state: 'answered', check });
    } catch (e) {
      setAsked({ state: 'problem', why: said(e) });
    }
  };

  const go = async () => {
    if (!previous || !chosen || !mayGo) return;
    const version = previous.version;
    const restore = chosen === 'restore' && copy;
    const asks = restore
      ? t('goBack.confirmRestore', { version, date: when(copy.atMs), file: kept?.setAsideAs ?? '' })
      : t('goBack.confirmKeep', { version });
    // Files that will be on this computer afterwards, where the version
    // gone back to cannot show them.
    const leaves = keptThere && (restore || !!copy || (kept?.setAside.length ?? 0) > 0);
    const message = leaves ? `${asks} ${t('goBack.confirmKeptThere', keptThere)}` : asks;
    const yes = restore ? t('goBack.confirmYesRestore') : t('goBack.confirmYes', { version });
    if (!(await confirmInApp(message, { yes, no: t('goBack.confirmNo'), danger: true }))) return;
    setProblem(null);
    setNote(null);
    setCallOffProblem(null);
    setCallingOff(false);
    calledOff.current = false;
    setGoing({ phase: 'download', downloaded: 0, total: null });
    const un = await ipc.onGoBackStep(setGoing);
    try {
      await ipc.goBack(version, chosen);
      // Only a failure returns; success ended this process.
    } catch (e) {
      // Called off by the person: said as what it is, not as a failure.
      if (calledOff.current) setNote({ ok: true, text: t('goBack.calledOff') });
      else setProblem(said(e));
    } finally {
      un();
      useStore.setState({ leaving: null });
      setGoing(null);
      setCallingOff(false);
      void readKept();
    }
  };

  /** Calls the going-back off, while it has changed nothing. */
  const callOff = async () => {
    setCallingOff(true);
    setCallOffProblem(null);
    // Marked before the answer: the going-back may end before this returns.
    calledOff.current = true;
    try {
      await ipc.goBackCancel();
    } catch (e) {
      // Past its download: it goes on, and says how it ended.
      calledOff.current = false;
      setCallingOff(false);
      setCallOffProblem(t('goBack.cancelProblem', { why: said(e) }));
    }
  };

  const deleteCopy = async () => {
    if (!copy) return;
    if (!(await confirmInApp(t('goBack.deleteCopyAsk', { date: when(copy.atMs) }), { yes: t('goBack.deleteCopyYes'), no: t('goBack.deleteNo'), danger: true }))) return;
    setDeleting(true);
    setNote(null);
    try {
      setKept(await ipc.keptCopyDelete());
      setChoice(null);
      setNote({ ok: true, text: t('goBack.copyDeleted') });
    } catch (e) {
      setNote({ ok: false, text: t('goBack.deleteProblem', { why: said(e) }) });
    } finally {
      setDeleting(false);
    }
  };

  const deleteSetAside = async (file: string, atMs: number) => {
    if (!(await confirmInApp(t('goBack.deleteSetAsideAsk', { file, date: when(atMs) }), { yes: t('goBack.deleteSetAsideYes'), no: t('goBack.deleteNo'), danger: true }))) return;
    setDeleting(true);
    setNote(null);
    try {
      setKept(await ipc.setAsideDelete(file));
      setNote({ ok: true, text: t('goBack.setAsideDeleted', { file }) });
    } catch (e) {
      setNote({ ok: false, text: t('goBack.deleteProblem', { why: said(e) }) });
    } finally {
      setDeleting(false);
    }
  };

  const putBack = async (file: string) => {
    if (!(await confirmInApp(t('goBack.putBackAsk', { file }), { yes: t('goBack.putBackYes'), no: t('goBack.putBackNo'), danger: true }))) return;
    setDeleting(true);
    setNote(null);
    try {
      setKept(await ipc.setAsidePutBack(file));
      setNote({ ok: true, text: t('goBack.putBackAsked', { file }) });
    } catch (e) {
      setNote({ ok: false, text: t('goBack.putBackProblem', { why: said(e) }) });
    } finally {
      setDeleting(false);
    }
  };

  const callOffPutBack = async () => {
    setDeleting(true);
    setNote(null);
    try {
      setKept(await ipc.setAsidePutBackCancel());
      setNote({ ok: true, text: t('goBack.putBackCalledOff') });
    } catch (e) {
      setNote({ ok: false, text: t('goBack.putBackProblem', { why: said(e) }) });
    } finally {
      setDeleting(false);
    }
  };

  /** Where the question has got to, in one line. */
  const askedLine = (() => {
    switch (asked.state) {
      case 'asking': return t('goBack.asking');
      case 'problem': return t('goBack.askProblem', { why: asked.why });
      case 'answered': return asked.check.previous
        ? t('goBack.found', { version: asked.check.previous.version, current: asked.check.current })
        : t('goBack.none', { current: asked.check.current });
      default: return '';
    }
  })();

  /** The step a going-back is at, in one line. */
  const stepLine = (() => {
    if (!going) return '';
    if (going.phase !== 'download') return t(`goBack.step.${going.phase}`);
    const done = going.total ? t('goBack.sizeOf', { done: size(going.downloaded), total: size(going.total) }) : size(going.downloaded);
    return t('goBack.step.download', { done });
  })();

  const busy = asked.state === 'asking' || !!going;
  return (
    <div className="cv-goback" data-region="go-back">
      <h3>{t('goBack.title')}</h3>
      <p className="cv-help">{t('goBack.hint')}</p>
      <div className="cv-row cv-update-row">
        <button type="button" className="cv-btn" data-action="ask-previous" disabled={busy || !!policy?.updateCheckOff || !isDesktop} onClick={() => void ask()}>
          {t('goBack.ask')}
        </button>
        <ManagedNote policyKey="updateCheck" />
        {askedLine && <span className={asked.state === 'problem' ? 'cv-help cv-update-problem' : 'cv-help'} data-hint="go-back" role="status">{askedLine}</span>}
      </div>
      {previous && (
        <div className="cv-update-found" data-region="previous-found" data-version={previous.version}>
          {previous.date && <p className="cv-help">{t('settings.updatePublished', { date: previous.date.slice(0, 10) })}</p>}
          <p className="cv-help" data-hint="go-back-what">{t('goBack.what', { version: previous.version })}</p>
          {keptThere && <p className="cv-help" data-hint="go-back-kept-there">{t('goBack.keptThere', keptThere)}</p>}
          <fieldset className="cv-fieldset cv-goback-data" data-field="go-back-data">
            <legend>{t('goBack.dataLegend')}</legend>
            <label className="cv-check">
              <input type="radio" name="go-back-data" value="keep" data-field="go-back-keep" checked={chosen === 'keep'} disabled={!canKeep || !!going} onChange={() => setChoice('keep')} />
              {t('goBack.keep')}
            </label>
            <p className="cv-help" data-hint="go-back-keep">
              {previous.keepRefused ? t('goBack.notOffered', { why: previous.keepRefused }) : t('goBack.keepHint', { version: previous.version })}
            </p>
            <label className="cv-check">
              <input type="radio" name="go-back-data" value="restore" data-field="go-back-restore" checked={chosen === 'restore'} disabled={!canRestore || !!going} onChange={() => setChoice('restore')} />
              {t('goBack.restore')}
            </label>
            <p className="cv-help" data-hint="go-back-restore">
              {copy && !restoreRefused
                ? t('goBack.restoreHint', { date: when(copy.atMs), size: size(copy.bytes), file: kept?.setAsideAs ?? '' })
                : t('goBack.notOffered', { why: restoreRefused ?? '' })}
            </p>
          </fieldset>
          <button type="button" className="cv-btn cv-btn-danger" data-action="go-back" disabled={!mayGo || !!going} onClick={() => void go()}>
            {t('goBack.go', { version: previous.version })}
          </button>
        </div>
      )}
      {problem && <p className="cv-help cv-update-problem" role="alert" data-hint="go-back-problem">{t('goBack.problem', { why: problem })}</p>}

      <div className="cv-goback-kept" data-region="kept-copy">
        <h3>{t('goBack.keptTitle')}</h3>
        <p className="cv-help">{t('goBack.keptHint')}</p>
        {copy ? (
          <div className="cv-row cv-update-row" data-field="kept-copy" data-file={copy.file}>
            <span>
              {t('goBack.keptCopy', { date: when(copy.atMs), version: copy.openedBy, size: size(copy.bytes) })}
              {copy.leftBy ? ` ${t('goBack.keptCopyLeftBy', { version: copy.leftBy })}` : ''}
            </span>
            <ShowInFolder path={copy.path} />
            <button type="button" className="cv-btn cv-btn-danger" data-action="delete-kept-copy" disabled={deleting || !!going} onClick={() => void deleteCopy()}>
              {t('goBack.deleteCopy')}
            </button>
          </div>
        ) : (
          <p className="cv-help" data-field="kept-copy-none">{t('goBack.keptNone')}</p>
        )}
        {kept?.missed && (
          <p className="cv-help" data-field="kept-copy-missed">
            {t('goBack.keptMissed', { version: kept.missed.openedBy, date: when(kept.missed.atMs), why: kept.missed.why })}
          </p>
        )}
      </div>
      {kept && kept.setAside.length > 0 && (
        <div className="cv-goback-kept" data-region="set-aside">
          <h3>{t('goBack.setAsideTitle')}</h3>
          <p className="cv-help">{t('goBack.setAsideHint')}</p>
          <ul className="cv-goback-files">
            {kept.setAside.map((f) => (
              <li key={f.file} data-file={f.file}>
                <span className="cv-mono">{f.file}</span>
                <span className="cv-help">{t('goBack.setAsideRow', { date: when(f.atMs), size: size(f.bytes) })}</span>
                <ShowInFolder path={f.path} />
                {kept.putBack === f.file ? (
                  <>
                    <span className="cv-help" role="status" data-hint="put-back-pending">{t('goBack.putBackPending')}</span>
                    <button type="button" className="cv-btn" data-action="call-off-put-back" disabled={deleting || !!going} onClick={() => void callOffPutBack()}>
                      {t('goBack.putBackCallOff')}
                    </button>
                  </>
                ) : (
                  <>
                    <button type="button" className="cv-btn" data-action="put-back-set-aside" disabled={deleting || !!going} onClick={() => void putBack(f.file)}>
                      {t('goBack.putBack')}
                    </button>
                    <button type="button" className="cv-btn cv-btn-danger" data-action="delete-set-aside" disabled={deleting || !!going} onClick={() => void deleteSetAside(f.file, f.atMs)}>
                      {t('goBack.deleteSetAside')}
                    </button>
                  </>
                )}
              </li>
            ))}
          </ul>
        </div>
      )}
      {note && <p className={note.ok ? 'cv-help' : 'cv-help cv-update-problem'} role={note.ok ? 'status' : 'alert'} data-hint="go-back-note">{note.text}</p>}

      {going && previous && (
        <div className="cv-modal-backdrop" role="presentation">
          <div ref={keepKeyboardIn} className="cv-modal" role="alertdialog" aria-modal="true" aria-busy="true" aria-label={t('goBack.goingTitle', { version: previous.version })} data-region="going-back" data-phase={going.phase}>
            <h2>{t('goBack.goingTitle', { version: previous.version })}</h2>
            <p role="status" data-hint="going-back">{stepLine}</p>
            <p>{t('goBack.goingHint')}</p>
            {going.phase === 'download' && (
              <>
                <p className="cv-help" data-hint="going-back-cancel">{callingOff ? t('goBack.cancelling') : t('goBack.cancelHint')}</p>
                {callOffProblem && <p className="cv-help cv-update-problem" role="alert" data-hint="going-back-cancel-problem">{callOffProblem}</p>}
                <div className="cv-modal-actions">
                  <button type="button" className="cv-btn" data-action="cancel-go-back" disabled={callingOff} onClick={() => void callOff()}>
                    {t('goBack.cancel')}
                  </button>
                </div>
              </>
            )}
            {going.phase !== 'download' && callOffProblem && <p className="cv-help cv-update-problem" role="alert" data-hint="going-back-cancel-problem">{callOffProblem}</p>}
          </div>
        </div>
      )}
    </div>
  );
}
