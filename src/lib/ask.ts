/**
 * A question asked in the window's own dialog.
 *
 * The engine's `confirm` and `prompt` are not to be relied on in the
 * installed application: the dialog plugin replaces `confirm` with a function
 * that returns a promise, so `if (!window.confirm(…)) return` went ahead with
 * no question asked, and WKWebView draws no `prompt` at all. A question asked
 * here is drawn by the window (`AskDialog`), the same on every platform, and
 * is answered once: by a button, by Enter in its field, or by Escape, which
 * always means no.
 */
import { useSyncExternalStore } from 'react';

export interface Question {
  message: string;
  /** The words on the button that goes ahead, and on the one that does not. */
  yes: string;
  no: string;
  /** Whether going ahead takes something away. */
  danger: boolean;
  /** A line of text to ask for; absent for a yes or a no. */
  text?: { label: string; value: string };
}

type Asked = Question & { settle: (answer: boolean | string | null) => void };

let asked: Asked | null = null;
const listeners = new Set<() => void>();
const tell = () => {
  for (const l of [...listeners]) l();
};

function put(question: Question, settle: Asked['settle']) {
  // One question at a time: a second one is the answer "no" to the first.
  asked?.settle(asked.text ? null : false);
  asked = { ...question, settle };
  tell();
}

/** Yes or no. Resolves false when the question is left unanswered.
 *  `untilTrue` watches for what makes the question pointless: it is handed
 *  what to call then, which takes the question away and goes ahead, and
 *  returns what stops the watching. */
export function confirmInApp(
  message: string,
  words: { yes: string; no: string; danger?: boolean; untilTrue?: (goAhead: () => void) => () => void },
): Promise<boolean> {
  return new Promise((resolve) => {
    let stop: () => void = () => undefined;
    const settle = (a: boolean | string | null) => {
      stop();
      resolve(a === true);
    };
    put({ message, yes: words.yes, no: words.no, danger: words.danger ?? false }, settle);
    if (words.untilTrue) stop = words.untilTrue(() => { if (asked?.settle === settle) answerQuestion(true); });
  });
}

/** A line of text. Resolves null when the question is left. */
export function askForText(message: string, label: string, value: string, words: { yes: string; no: string }): Promise<string | null> {
  return new Promise((resolve) => {
    put({ message, yes: words.yes, no: words.no, danger: false, text: { label, value } }, (a) => resolve(typeof a === 'string' ? a : null));
  });
}

/** The answer to the question on screen, if there is one. */
export function answerQuestion(answer: boolean | string | null) {
  const was = asked;
  if (!was) return;
  asked = null;
  tell();
  was.settle(answer);
}

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
};
const current = (): Question | null => asked;

/** The question on screen, for the dialog that draws it. */
export function useQuestion(): Question | null {
  return useSyncExternalStore(subscribe, current, current);
}
