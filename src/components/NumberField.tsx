import { useRef, useState, type InputHTMLAttributes } from 'react';

import { onEnter, onLeave, shown, whileTyping } from '../lib/numberDraft';

type Props = Omit<InputHTMLAttributes<HTMLInputElement>, 'value' | 'defaultValue' | 'onChange' | 'min' | 'max'> & {
  value: number | null;
  /** Called with each number the field takes. */
  onCommit: (value: number | null) => void;
  min?: number;
  max?: number;
  /** The field may be left empty, for no number. */
  optional?: boolean;
  /**
   * Whether a number already in range is taken while it is still being
   * typed (the default). Off for a number that acts as soon as it is taken:
   * every digit on the way to 120 would be acted on, 1 and 12 first. Such a
   * field takes its number when it is left or Enter is pressed.
   */
  live?: boolean;
};

/**
 * A field for a whole number that leaves the text as it is typed: a number
 * already in range is taken at once (unless `live` is off), anything else
 * when the field is left or Enter is pressed (put in range, or the value
 * before put back). Escape puts back the value the field had when it was
 * entered, whatever was taken while typing. In a form, Enter sends the form
 * only with the number as typed: where the field had to correct it, Enter
 * corrects and the form waits for the next one. See `lib/numberDraft`.
 */
export function NumberField({ value, onCommit, min, max, optional, live = true, onBlur, onKeyDown, onFocus, ...rest }: Props) {
  const rule = { min, max, optional };
  const [draft, setDraft] = useState(shown(value));
  const [editing, setEditing] = useState(false);
  // A value changed from elsewhere is shown, unless it is being typed over.
  const [seen, setSeen] = useState(value);
  if (seen !== value && !editing) {
    setSeen(value);
    setDraft(shown(value));
  }
  // The value the field had when it was entered: what Escape puts back.
  const entered = useRef(value);
  const take = (next: number | null) => {
    setDraft(shown(next));
    setSeen(next);
    if (next !== value) onCommit(next);
  };
  return (
    <input
      {...rest}
      min={min}
      max={max}
      value={draft}
      onFocus={(e) => {
        setEditing(true);
        entered.current = value;
        onFocus?.(e);
      }}
      onChange={(e) => {
        setDraft(e.target.value);
        if (!live) return;
        const now = whileTyping(e.target.value, rule);
        if (now && now.value !== value) onCommit(now.value);
      }}
      onBlur={(e) => {
        setEditing(false);
        take(onLeave(e.target.value, value, rule));
        onBlur?.(e);
      }}
      onKeyDown={(e) => {
        if (e.key === 'Enter') {
          const { value: next, corrected } = onEnter(e.currentTarget.value, value, rule);
          const form = e.currentTarget.form;
          const late = next !== value;
          take(next);
          entered.current = next;
          if (corrected) {
            // Not the number that was typed: shown first, sent by the next
            // Enter or the form's own button.
            e.preventDefault();
          } else if (late && form) {
            // The form reads the number from its own state, which has it
            // only after this key has been handled: sent then.
            e.preventDefault();
            setTimeout(() => form.requestSubmit(), 0);
          }
        }
        if (e.key === 'Escape') take(entered.current);
        onKeyDown?.(e);
      }}
    />
  );
}
