import { useEffect, useRef, useState } from 'react';
import { typedPort } from '../lib/typedPort';

/**
 * A port field that can be emptied while a new port is typed. It hands its
 * owner the port each time the text is one, and says through `onValid`
 * whether the text is a port at all, so the owner can hold back what needs
 * one. A port set from outside (a profile, a kept scan) replaces the text.
 *
 * `revision` is how the form around the field says a port was set from
 * outside when it is the port the form already held: an emptied field is
 * still that port to the form, so a profile with the same port changes no
 * value, and without this the field would stay empty and the run held back.
 * The form counts it up each time it sets the port itself.
 *
 * With `onClear` the field may stay empty: that is the usual port, which
 * `placeholder` says, and the owner is told the port was taken out.
 *
 * With `whenLeft` the port is handed over when the field is left or Enter
 * is pressed, not at every key: for a port that is kept as soon as it is
 * taken, 2222 would be 2, 22 and 222 first, and the owner that keeps
 * nothing for 22 would empty the field under the person typing. A text that
 * is no port is then put back, and so is any by Escape.
 */
export function PortInput({
  value,
  onChange,
  onValid,
  disabled,
  className = 'cv-input',
  revision = 0,
  onClear,
  whenLeft = false,
  restore = false,
  placeholder,
  field,
}: {
  value: number | undefined;
  onChange: (port: number) => void;
  onValid?: (valid: boolean) => void;
  disabled?: boolean;
  className?: string;
  revision?: number;
  onClear?: () => void;
  whenLeft?: boolean;
  /** Left with no port in it, the field shows the one its owner holds again. */
  restore?: boolean;
  placeholder?: string;
  /** Names the field for a check of the page. */
  field?: string;
}) {
  const [text, setText] = useState(String(value ?? ''));
  // A port set from outside replaces what is typed, unless what is typed is it.
  const [given, setGiven] = useState({ value, revision });
  if (value !== given.value || revision !== given.revision) {
    setGiven({ value, revision });
    if ((typedPort(text) ?? undefined) !== value) setText(String(value ?? ''));
  }
  const valid = typedPort(text) !== null || (onClear !== undefined && text.trim() === '');
  useEffect(() => {
    onValid?.(valid);
    // Told when the answer changes; a new callback is no reason to tell again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [valid]);
  /** Hands over what is typed, where that is not what the owner holds. */
  const leave = () => {
    if (!valid) setText(String(value ?? ''));
    else if ((typedPort(text) ?? undefined) === value) return;
    else if (typedPort(text) === null) onClear?.();
    else onChange(typedPort(text)!);
  };
  // A field taken away while it is typed in (another device selected, the
  // tab changed) is told of no blur, so what it held is handed over then.
  const last = useRef(leave);
  useEffect(() => {
    last.current = whenLeft ? leave : () => undefined;
  });
  useEffect(() => () => last.current(), []);
  return (
    <input
      className={className}
      type="number"
      inputMode="numeric"
      min={1}
      max={65535}
      value={text}
      placeholder={placeholder}
      data-field={field}
      disabled={disabled}
      aria-invalid={!valid || undefined}
      onBlur={whenLeft ? leave : restore ? () => { if (!valid) setText(String(value ?? '')); } : undefined}
      onKeyDown={whenLeft ? (e) => {
        if (e.key === 'Escape') setText(String(value ?? ''));
        // Saving reads the document, which has to hold the port by then.
        else if (e.key === 'Enter' || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's')) leave();
      } : undefined}
      onChange={(e) => {
        const next = e.target.value;
        setText(next);
        if (whenLeft) return;
        const port = typedPort(next);
        if (port !== null) onChange(port);
        // Emptied, and not a text the browser reads as no number.
        else if (next.trim() === '' && !e.target.validity?.badInput) onClear?.();
      }}
    />
  );
}
