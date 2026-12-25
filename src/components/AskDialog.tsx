/**
 * The window's own question: a yes or a no, or a line of text.
 *
 * Drawn once, by the application, for whatever `lib/ask` is asked. The
 * button that does not go ahead has the focus when it opens, so Enter on a
 * question that takes something away takes nothing away; Escape is "no"
 * wherever the focus is, and no more than that: a dialog the question lies
 * over does not hear it.
 *
 * The keyboard stays in the question while it is open (`keepKeyboardIn`):
 * what is behind a question is not to be changed while it is being
 * answered, least of all the thing it asks about.
 */
import { useEffect, useState } from 'react';

import { answerQuestion, useQuestion } from '../lib/ask';
import { keepKeyboardIn } from '../lib/keptKeyboard';

export function AskDialog() {
  const question = useQuestion();
  const [text, setText] = useState('');

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- local state follows a prop or store value and is reset when it changes
    setText(question?.text?.value ?? '');
  }, [question]);

  if (!question) return null;
  const leave = () => answerQuestion(question.text ? null : false);
  const go = () => answerQuestion(question.text ? text : true);
  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-ask" role="dialog" aria-modal="true" aria-label={question.message} data-region="ask">
        <p>{question.message}</p>
        {question.text && (
          <label className="cv-field">
            <span>{question.text.label}</span>
            <input
              className="cv-input"
              autoFocus
              value={text}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') go();
              }}
            />
          </label>
        )}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" data-action="ask-no" data-escape autoFocus={!question.text} onClick={leave}>
            {question.no}
          </button>
          <button type="button" className={`cv-btn${question.danger ? ' is-danger' : ' cv-btn-start'}`} data-action="ask-yes" onClick={go}>
            {question.yes}
          </button>
        </div>
      </div>
    </div>
  );
}
