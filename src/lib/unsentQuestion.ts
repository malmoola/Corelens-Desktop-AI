/**
 * A question written for the assistant and not sent, kept with its project.
 *
 * What is typed in the chat's box, and what it is about, is there again when
 * the project is opened again, however the chat was left: closed with the
 * project, for a visit to Settings, or with the application. It is kept on
 * this computer beside the project's other window state, never in the
 * project, which travels; shown in its own project and in no other; and gone
 * once it is sent, cleared, or its project is deleted.
 */
export interface Unsent {
  text: string;
  /** The device, link or finding it is about. */
  context: string | null;
  /** Corelens wrote it, and it was not cleared since. */
  drafted?: boolean;
}

const KEY = (projectId: string) => `corelens.question.${projectId}`;

/** Keeps what is in the box; nothing in it and nothing it is about is nothing
 *  to keep. */
export function keepQuestion(projectId: string, question: Unsent): void {
  try {
    if (question.text.trim() || question.context) localStorage.setItem(KEY(projectId), JSON.stringify(question));
    else localStorage.removeItem(KEY(projectId));
  } catch {
    /* storage full or blocked: it is in the box, and no longer than that */
  }
}

export function keptQuestion(projectId: string): Unsent | null {
  try {
    const raw = localStorage.getItem(KEY(projectId));
    if (!raw) return null;
    const got = JSON.parse(raw) as Partial<Unsent> | null;
    if (typeof got?.text !== 'string') return null;
    return {
      text: got.text,
      context: typeof got.context === 'string' ? got.context : null,
      ...(got.drafted === true ? { drafted: true } : {}),
    };
  } catch {
    return null;
  }
}

export function forgetQuestion(projectId: string): void {
  keepQuestion(projectId, { text: '', context: null });
}
