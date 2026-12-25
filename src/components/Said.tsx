import { restamp } from '../lib/stamps';
import { useTimes } from './useTimes';

/**
 * A sentence the backend wrote, as the window shows it: the commands in
 * it, which it marks with backquotes, as commands, and its moments the way
 * the Times setting says.
 */
export function Said({ text }: { text: string }) {
  const times = useTimes();
  return (
    <>
      {text.split('`').map((p, i) =>
        i % 2 === 1 ? (
          <code key={i} className="cv-mono">
            {p}
          </code>
        ) : (
          <span key={i}>{restamp(p, times.when)}</span>
        ),
      )}
    </>
  );
}
