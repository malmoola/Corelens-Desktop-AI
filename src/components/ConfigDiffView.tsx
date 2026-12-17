import { Fragment } from 'react';

import { t } from '../i18n';
import { hunkPath, hunkRange } from '../lib/configDiff';
import type { DiffHunk } from '../lib/ipc';

const MARK = { same: '  ', added: '+ ', removed: '- ' } as const;

/**
 * A configuration diff in hunks: each headed by the sections it is in and
 * its line ranges, every line numbered before and after, the unchanged
 * stretches between hunks left out and counted. What is drawn is the text
 * of the captures as they were filed, masked as they were.
 */
export function ConfigDiffView({ hunks }: { hunks: readonly DiffHunk[] }) {
  if (hunks.length === 0) return null;
  // Numbers are padded to the widest on either side, so the columns line up.
  const width = String(
    hunks.reduce((m, h) => Math.max(m, h.oldStart + h.oldLines, h.newStart + h.newLines), 0),
  ).length;
  const no = (n: number | null) => (n === null ? '' : String(n)).padStart(width, ' ');
  return (
    <div className="cv-diff-hunks">
      {hunks.map((h, i) => (
        <Fragment key={i}>
          {h.skippedBefore > 0 && (
            <p className="cv-diff-gap" data-region="diff-gap">
              {t('backup.diffUnchanged', { count: h.skippedBefore })}
            </p>
          )}
          <p className="cv-diff-hunk-head" data-region="hunk-head">
            <span className="cv-diff-path cv-mono">{hunkPath(h) || t('backup.diffTopLevel')}</span>{' '}
            <span className="cv-diff-range cv-mono">{hunkRange(h)}</span>
          </p>
          <pre className="cv-diff-body">
            {h.lines.map((l, j) => (
              <span key={j} className={`is-${l.kind}`}>
                <span className="cv-diff-no">{no(l.old)}</span>
                <span className="cv-diff-no">{no(l.new)}</span>
                {MARK[l.kind]}
                {l.value}
                {'\n'}
              </span>
            ))}
          </pre>
        </Fragment>
      ))}
    </div>
  );
}
