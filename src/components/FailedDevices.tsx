/**
 * The devices a run could not reach, grouped by why, with what to do about
 * each cause.
 *
 * Grouped, because four controller-managed access points read as four
 * identical timeouts invite the wrong fix, a longer timeout: as one group
 * they say the devices are up and offer no SSH.
 *
 * The list can be acted on: its addresses, or one cause's, made the seeds of
 * the next run, or copied. A group that timed out is tried again after
 * raising Give up after, one whose login was refused after choosing another
 * login. Nothing is sent from here; the person still presses Discover.
 */
import { memo, useMemo, useState } from 'react';

import { t } from '../i18n';
import { dockOwnerWindow } from '../lib/dockWindow';
import { failureAddresses, failureGroups, reasonWithoutAddress } from '../lib/failures';
import type { CrawlFailure } from '../lib/ipc';
import { openFile } from '../lib/openFile';

/** The two things to do with a list of addresses that failed. */
function Actions({ addresses, scope, onSeed, onCopy }: {
  addresses: string[];
  /** `all` for the whole list, `group` for one cause: on the element, for the harnesses. */
  scope: 'all' | 'group';
  onSeed: (addresses: string[]) => void;
  onCopy: (addresses: string[]) => void;
}) {
  return (
    <span className="cv-failed-actions" data-scope={scope}>
      <button type="button" className="cv-btn cv-btn-small" data-action="failed-as-seeds"
        title={t('discover.failed.asSeedsTitle')} onClick={() => onSeed(addresses)}>
        {t('discover.failed.asSeeds', { count: addresses.length })}
      </button>
      <button type="button" className="cv-btn cv-btn-small" data-action="failed-copy" onClick={() => onCopy(addresses)}>
        {t('discover.failed.copy')}
      </button>
    </span>
  );
}

export const FailedDevices = memo(function FailedDevices({ failures, onUseAsSeeds }: {
  failures: CrawlFailure[];
  /** Makes these addresses the seeds of the next run. */
  onUseAsSeeds: (addresses: string[]) => void;
}) {
  const groups = useMemo(() => failureGroups(failures), [failures]);
  const all = useMemo(() => failureAddresses(failures), [failures]);
  // What the last press came to, for as long as the list is the one it was said of.
  const [said, setSaid] = useState<{ of: CrawlFailure[]; text: string } | null>(null);
  const note = said?.of === failures ? said.text : null;
  const seed = (addresses: string[]) => {
    onUseAsSeeds(addresses);
    setSaid({ of: failures, text: t('discover.failed.seeded', { count: addresses.length }) });
  };
  const copy = (addresses: string[]) => {
    void dockOwnerWindow()
      .navigator.clipboard.writeText(addresses.join('\n'))
      .then(() => setSaid({ of: failures, text: t('discover.failed.copied', { count: addresses.length }) }))
      .catch(() => setSaid({ of: failures, text: t('discover.failed.notCopied') }));
  };
  if (failures.length === 0) return null;
  return (
    <details className="cv-discover-failures" data-region="discover-failed">
      <summary>{t('discover.failed.title', { count: failures.length })}</summary>
      <p className="cv-failed-all">
        <Actions addresses={all} scope="all" onSeed={seed} onCopy={copy} />
        {note && <span className="cv-help" role="status" data-hint="failed-note">{note}</span>}
      </p>
      {groups.map((group) => (
        <div className="cv-failure-group" key={group.key} data-group={group.key}>
          <h5>
            {group.heading} <span className="cv-muted">({group.failures.length})</span>
            {/* One cause among several can be tried again by itself. */}
            {groups.length > 1 && <Actions addresses={failureAddresses(group.failures)} scope="group" onSeed={seed} onCopy={copy} />}
          </h5>
          {group.advice && <p className="cv-help">{group.advice}</p>}
          <ul>
            {group.failures.map((f, i) => (
              <li key={`${f.address}-${i}`} data-address={f.address}>
                <code>{f.address}</code>
                {group.reasonPerDevice && <> — {reasonWithoutAddress(f.address, f.reason)}</>}
                {/* A device that answered and then never reached a prompt
                    left what it sent on disk. The path is shown rather than
                    hidden behind a button, because the whole point is that
                    somebody can find the file and send it on, often from a
                    different machine to this one. */}
                {f.transcriptPath && (
                  <div className="cv-failure-log">
                    <span className="cv-help">{t('discover.failed.transcript')}</span>
                    <code className="cv-failure-log-path">{f.transcriptPath}</code>
                    <button type="button" className="cv-btn cv-btn-small"
                      onClick={() => void dockOwnerWindow().navigator.clipboard.writeText(f.transcriptPath ?? '')}>
                      {t('crawl.support.copyPath')}
                    </button>
                    <button type="button" className="cv-btn cv-btn-small"
                      onClick={() => void openFile(f.transcriptPath ?? '', true)}>
                      {t('crawl.support.openFolder')}
                    </button>
                  </div>
                )}
              </li>
            ))}
          </ul>
        </div>
      ))}
    </details>
  );
});
