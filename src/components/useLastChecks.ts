/**
 * How the open project's checks last stood, for what is on screen once they
 * have stopped, or have not been started since it was opened.
 *
 * Stopping clears every result, and rightly: nothing is known of a device
 * that is not being checked. But the project is not one that was never
 * checked, and its card on the start screen says how it stood. The project
 * says the same from the same line, always with when that was and never in
 * the colours of a live state.
 */
import { useSyncExternalStore } from 'react';

import { readSummary, subscribeSummaries, type ProjectSummary } from '../lib/projectSummary';
import { useStore } from '../state/store';
import { t } from '../i18n';

/** The line of the open project, where its checks have ever said anything. */
export function useLastChecks(): (ProjectSummary & { checkedAt: number }) | null {
  const id = useStore((s) => s.meta?.id ?? null);
  const snapshot = () => (id === null ? null : readSummary(id));
  const line = useSyncExternalStore(subscribeSummaries, snapshot, snapshot);
  return line !== null && line.checkedAt !== null ? (line as ProjectSummary & { checkedAt: number }) : null;
}

/** The counts of a line in words, as its card has them. */
export function countsSaid(s: ProjectSummary): string {
  return [
    t('projectScreen.health.healthy', { count: s.healthy }),
    t('projectScreen.health.warning', { count: s.warning }),
    t('projectScreen.health.down', { count: s.down }),
    ...(s.unknown > 0 ? [t('projectScreen.health.unknown', { count: s.unknown })] : []),
  ].join(' · ');
}
