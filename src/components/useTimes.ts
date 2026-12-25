/**
 * The Times setting, for whatever shows an instant.
 *
 * Settings → Display → Times chooses one of four ways to write a
 * timestamp, and everything a person reads in the window is written that
 * way: a run's start in a list, a record in the ledger, when this window
 * last saved. A component takes `useTimes()`, which follows the setting;
 * a line said once from outside a component (a status message) takes
 * `timesNow()`, read when it is asked.
 */
import { useMemo } from 'react';

import { formatClock, formatDay, formatTime, withTimes, type TimeFormat } from '../lib/timeFormat';
import { useStore } from '../state/store';

export interface Times {
  /** The day and the time; without seconds where a minute is close enough. */
  when: (ms: number, seconds?: boolean) => string;
  /** The time of day alone, where the day is plain or beside the point. */
  clock: (ms: number, seconds?: boolean) => string;
  /** The day alone. */
  day: (ms: number) => string;
  /** A sentence from the backend, with the times in it written the chosen way. */
  text: (sentence: string) => string;
}

const times = (format: TimeFormat): Times => ({
  when: (ms, seconds = true) => formatTime(ms, format, seconds),
  clock: (ms, seconds = true) => formatClock(ms, format, seconds),
  day: (ms) => formatDay(ms, format),
  text: (sentence) => withTimes(sentence, format),
});

/** The setting's formatter, for a component: it is drawn again when the setting changes. */
export function useTimes(): Times {
  const format = useStore((s) => s.settings.timeFormat);
  return useMemo(() => times(format), [format]);
}

/** The same outside a component, as the setting stands when this is called. */
export function timesNow(): Times {
  return times(useStore.getState().settings.timeFormat);
}
