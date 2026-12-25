/**
 * A screen's own line about what was just done, let go of as the status
 * line is (lib/statusLifetime): by itself, once there has been time to read
 * it, and as soon as what it is about has moved on.
 */
import { useEffect, useRef } from 'react';

import { lifetimeMs } from '../lib/statusLifetime';

/** How soon a line that is pointed at, or that nobody is there to read, is
 *  looked at again. */
const AGAIN_MS = 5_000;

/**
 * `line` is a new object each time something is said, the same words or
 * not. `about`: what the line speaks of; when any of it changes without a
 * new line, the line is old. One that names a file it wrote (`lasting`)
 * stays its time whatever is done meanwhile.
 */
export function useLineLifetime(
  line: { text: string } | null,
  lasting: boolean,
  about: readonly unknown[],
  held: () => boolean,
  clear: () => void,
): void {
  const now = useRef({ held, clear });
  useEffect(() => {
    now.current = { held, clear };
  });
  useEffect(() => {
    if (!line) return;
    let timer = 0;
    const go = () => {
      if (document.hidden || now.current.held()) timer = window.setTimeout(go, AGAIN_MS);
      else now.current.clear();
    };
    timer = window.setTimeout(go, lifetimeMs(line.text, lasting));
    return () => window.clearTimeout(timer);
  }, [line, lasting]);
  const seen = useRef({ line, about });
  useEffect(() => {
    const was = seen.current;
    seen.current = { line, about };
    if (line && line === was.line && !lasting && about.some((x, i) => x !== was.about[i])) now.current.clear();
  });
}
