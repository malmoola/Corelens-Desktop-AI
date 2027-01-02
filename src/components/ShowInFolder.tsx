/**
 * "Show in folder", beside a path the application has just written.
 *
 * An export or a backup ended with its path as text, and getting to the
 * file was by hand: reading the path and walking to it in the system's file
 * browser. This opens the folder the file is in, and never the file itself.
 * In a browser there is no folder to open (the file went to its downloads),
 * so nothing is drawn there.
 */
import { useCallback, useState } from 'react';

import { t } from '../i18n';
import { isDesktop } from '../lib/ipc';
import { openFile } from '../lib/openFile';
import { statusWrittenPath, useStore } from '../state/store';

export function ShowInFolder({
  path,
  label,
  className = 'cv-link-btn cv-show-in-folder',
}: {
  /** A file (its folder is shown) or a folder (shown itself). */
  path: string | null | undefined;
  label?: string;
  className?: string;
}) {
  if (!path || !isDesktop) return null;
  return (
    <button
      type="button"
      className={className}
      data-action="show-in-folder"
      onClick={() => {
        // A folder moved or deleted since is said, not swallowed.
        openFile(path, true).catch((e: unknown) =>
          useStore.getState().setStatusMessage(e instanceof Error ? e.message : String(e)),
        );
      }}
    >
      {label ?? t('export.showInFolder')}
    </button>
  );
}

/** Where an export went, said with the button that opens the folder: for a
 *  panel with no line of its own. Nothing until there is a path. */
export function SavedTo({ path }: { path: string | null }) {
  if (!path) return null;
  return (
    <p className="cv-help" role="status" data-hint="saved-to">
      {t('changes.saved', { path })} <ShowInFolder path={path} />
    </p>
  );
}

/** The same button for what the status line last said was written. */
export function StatusShowInFolder() {
  const path = useStore(statusWrittenPath);
  return <ShowInFolder path={path} />;
}

/**
 * For a panel that says in a line of its own where a file went: keeps the
 * path with the line that named it, and gives it back only while that line
 * is still the one shown. A later line (a failure, another result) has no
 * button left over from the file before.
 *
 *     const [written, keepWritten] = useWrittenPath(note);
 *     keepWritten(line, path); setNote(line);
 *     <ShowInFolder path={written} />
 */
export function useWrittenPath(shown: string | null | undefined): readonly [string | null, (line: string, path: string) => void] {
  const [kept, setKept] = useState<{ line: string; path: string } | null>(null);
  const keep = useCallback((line: string, path: string) => setKept({ line, path }), []);
  return [kept && kept.line === shown ? kept.path : null, keep] as const;
}
