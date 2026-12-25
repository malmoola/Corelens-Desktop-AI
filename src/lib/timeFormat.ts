import { dtg, dtgClock, dtgDay } from './dtg';

/**
 * How a timestamp is written.
 *
 * DTG is what a network or military operator reads at a glance and what goes
 * in a change record — but it is not universal, and someone who has never
 * used one sees a wall of digits. So the same instant can be written four
 * ways, and the choice is remembered for the machine rather than stored in
 * the document: two people looking at the same diagram may want different
 * clocks, and neither is wrong.
 */
export type TimeFormat = 'dtg-zulu' | 'dtg-local' | 'local-24' | 'local-12';

/** How a sheet writes its own times: the Times setting, or UTC as the text
 *  of a report writes them, for a sheet that is one of that report's pages. */
export type SheetTime = TimeFormat | 'utc';

export const TIME_FORMATS: { value: TimeFormat; label: string }[] = [
  { value: 'dtg-zulu', label: 'DTG (Zulu)' },
  { value: 'dtg-local', label: 'DTG (local)' },
  { value: 'local-24', label: '24-hour clock' },
  { value: 'local-12', label: '12-hour clock' },
];

const pad = (n: number) => String(n).padStart(2, '0');

/** The machine's own zone, said the way a person would: "CDT (UTC−05:00)". */
export function zoneLabel(at: number = Date.now()): string {
  let name: string;
  try {
    // The short zone name the platform knows — CDT, GMT+3, and so on.
    const parts = new Intl.DateTimeFormat(undefined, { timeZoneName: 'short' }).formatToParts(
      new Date(at),
    );
    name = parts.find((p) => p.type === 'timeZoneName')?.value ?? '';
  } catch {
    name = '';
  }
  // The offset, which is unambiguous even where the abbreviation is not.
  const mins = -new Date(at).getTimezoneOffset();
  const sign = mins < 0 ? '\u2212' : '+';
  const abs = Math.abs(mins);
  const offset = `UTC${sign}${pad(Math.floor(abs / 60))}:${pad(abs % 60)}`;
  return name && !name.startsWith('GMT') ? `${name} (${offset})` : offset;
}

/**
 * One instant, written the chosen way. `seconds` matters wherever a device
 * can drop and recover inside a minute.
 */
export function formatTime(ms: number, format: SheetTime, seconds = true): string {
  if (!Number.isFinite(ms)) return '—';
  const d = new Date(ms);
  switch (format) {
    case 'utc':
      return `${d.toISOString().slice(0, seconds ? 19 : 16).replace('T', ' ')} UTC`;
    case 'dtg-zulu':
      return dtg(ms, { seconds });
    case 'dtg-local':
      return dtg(ms, { seconds, local: true });
    case 'local-24':
      return (
        `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ` +
        `${pad(d.getHours())}:${pad(d.getMinutes())}` +
        (seconds ? `:${pad(d.getSeconds())}` : '')
      );
    case 'local-12': {
      const h24 = d.getHours();
      const h = h24 % 12 === 0 ? 12 : h24 % 12;
      const suffix = h24 < 12 ? 'AM' : 'PM';
      return (
        `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ` +
        `${h}:${pad(d.getMinutes())}` +
        (seconds ? `:${pad(d.getSeconds())}` : '') +
        ` ${suffix}`
      );
    }
  }
}

/** A time as the backend writes one into a sentence: `2026-12-25 11:36:47 UTC`. */
const IN_A_SENTENCE = /\b(\d{4})-(\d\d)-(\d\d) (\d\d):(\d\d):(\d\d) UTC\b/g;

/**
 * A sentence from the backend with its times written the chosen way, as
 * every other time beside it is. The backend writes for a file and an
 * assistant as well, which have no setting: always one form, in UTC.
 */
export function withTimes(text: string, format: TimeFormat): string {
  return text.replace(IN_A_SENTENCE, (_whole, y: string, mo: string, d: string, h: string, mi: string, s: string) =>
    formatTime(Date.UTC(Number(y), Number(mo) - 1, Number(d), Number(h), Number(mi), Number(s)), format, true));
}

/**
 * The time of day alone, written the chosen way: for a line that needs no
 * day, such as when this window last saved or when a countdown ends.
 */
export function formatClock(ms: number, format: TimeFormat, seconds = true): string {
  if (!Number.isFinite(ms)) return '—';
  const d = new Date(ms);
  const sec = seconds ? `:${pad(d.getSeconds())}` : '';
  switch (format) {
    case 'dtg-zulu':
      return dtgClock(ms, { seconds });
    case 'dtg-local':
      return dtgClock(ms, { seconds, local: true });
    case 'local-24':
      return `${pad(d.getHours())}:${pad(d.getMinutes())}${sec}`;
    case 'local-12': {
      const h24 = d.getHours();
      const h = h24 % 12 === 0 ? 12 : h24 % 12;
      return `${h}:${pad(d.getMinutes())}${sec} ${h24 < 12 ? 'AM' : 'PM'}`;
    }
  }
}

/**
 * The day alone, written the chosen way: for a line that needs no time of
 * day, such as the date in a drawing's title block.
 */
export function formatDay(ms: number, format: SheetTime): string {
  if (!Number.isFinite(ms)) return '—';
  const d = new Date(ms);
  switch (format) {
    case 'utc':
      return d.toISOString().slice(0, 10);
    case 'dtg-zulu':
      return dtgDay(ms);
    case 'dtg-local':
      return dtgDay(ms, { local: true });
    case 'local-24':
    case 'local-12':
      return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  }
}

/** Is this format in the machine's own zone rather than Zulu? */
export function isLocalFormat(format: TimeFormat): boolean {
  return format !== 'dtg-zulu';
}
