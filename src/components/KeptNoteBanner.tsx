/**
 * What the last start did about a going-back that had not finished, or
 * about data set aside that was asked to be put back.
 *
 * A going-back hands the data to an installer and ends the application. If
 * that installer never finishes, the same version starts again; before it
 * opens the data it puts back what it had set aside, and it says so here,
 * at the top of the window, until the person has read it. The same place
 * says that data set aside was made the data again when that was asked for,
 * or why it could not be.
 *
 * Read once per window when it opens. The store's copy never goes back and
 * keeps nothing for it, so it asks for nothing.
 */
import { useEffect } from 'react';
import { create } from 'zustand';

import { t } from '../i18n';
import { ipc, isDesktop, type KeptNote } from '../lib/ipc';

/** What a start had to say, in the person's words. */
export function keptNoteText(note: KeptNote): string {
  const said = {
    from: note.from ?? '',
    to: note.to ?? '',
    file: note.file ?? '',
    setAside: note.setAside ?? '',
    why: note.why ?? '',
  };
  switch (note.what) {
    case 'dataPutBack': return t('keptNote.dataPutBack', said);
    case 'dataAsItWas': return t('keptNote.dataAsItWas', said);
    case 'notPutBack': return t('keptNote.notPutBack', said);
    case 'putBackAsAsked': return t('keptNote.putBackAsAsked', said);
    case 'notPutBackAsAsked': return t('keptNote.notPutBackAsAsked', said);
    default: return '';
  }
}

/** Whether the note says that something could not be done. */
const failed = (note: KeptNote) => note.what === 'notPutBack' || note.what === 'notPutBackAsAsked';

interface NoteState {
  note: KeptNote | null;
  problem: string | null;
  refresh: () => Promise<void>;
}

/** Kept outside the component: the start screen and a project each mount
 *  the banner, and opening a project must not bring a read one back. */
const useKeptNote = create<NoteState>((set) => ({
  note: null,
  problem: null,
  refresh: async () => {
    try {
      const note = (await ipc.keptData())?.note;
      // An answer that is not a note is none: nothing is said that was not written.
      set({ note: note && keptNoteText(note) ? note : null, problem: null });
    } catch {
      set({ note: null });
    }
  },
}));

let askedAtStart = false;

export function KeptNoteBanner() {
  const { note, problem } = useKeptNote();

  useEffect(() => {
    if (askedAtStart || !isDesktop) return;
    askedAtStart = true;
    void useKeptNote.getState().refresh();
  }, []);

  if (!note) return null;
  const read = async () => {
    try {
      await ipc.keptNoteRead();
      useKeptNote.setState({ note: null, problem: null });
    } catch (e) {
      useKeptNote.setState({ problem: t('keptNote.readProblem', { why: e instanceof Error ? e.message : String(e) }) });
    }
  };
  return (
    <div className="cv-kept-banner" role={failed(note) ? 'alert' : 'status'} data-region="kept-note" data-what={note.what}>
      <div className="cv-crash-banner-text">
        <span data-hint="kept-note">{keptNoteText(note)}</span>
        {problem && <span role="alert" className="cv-report-problem" data-hint="kept-note-problem">{problem}</span>}
      </div>
      <button type="button" className="cv-btn cv-btn-small" data-action="kept-note-read" onClick={() => void read()}>
        {t('keptNote.read')}
      </button>
    </div>
  );
}
