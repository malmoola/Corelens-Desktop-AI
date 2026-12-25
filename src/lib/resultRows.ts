/**
 * The results table of a run: what each cell says, and the order its rows
 * are shown in.
 *
 * The rows arrive in the order the run met the devices. A heading sorts
 * them by its column, ascending, then descending, then back to the run's
 * order, which says something of its own: the seed first, then what it
 * named.
 */
import { t } from '../i18n';
import type { Row } from './crawlRun';
import { platformName } from './discoveryNames';
import type { DeviceClassName } from './ipc';

export const CLASS_LABEL: Record<DeviceClassName, string> = {
  router: 'Router',
  switch: 'Switch',
  firewall: 'Firewall',
  'wireless-controller': 'Wireless controller',
  'access-point': 'Access point',
  phone: 'Phone',
  camera: 'Camera',
  printer: 'Printer',
  server: 'Server',
  endpoint: 'Endpoint',
  unknown: 'Unknown',
};

/** The columns a heading sorts by, in the order they stand. How comes next
 *  to the name: it says whether a device was logged in to, and at the end it
 *  was past the edge of a dock at the side. */
export const RESULT_COLUMNS = ['name', 'how', 'kind', 'address', 'platform'] as const;
export type ResultColumn = (typeof RESULT_COLUMNS)[number];
/** `null`: the order the run met the devices in. */
export type ResultSort = { key: ResultColumn; dir: 1 | -1 } | null;

/** What a device refused at its login, or was not given, by the catalogue's
 *  last word for it. */
const REFUSED = { login: 'refusedLogin', enable: 'refusedEnable', 'enable-missing': 'enableMissing' } as const;

/** How the device answered, so the table never overstates what is known. */
export function howLabel({ via, refused }: Pick<Row, 'via' | 'refused'>): string {
  if (refused) return t(`crawl.how.${REFUSED[refused]}`);
  return via === 'ssh' ? t('crawl.how.ssh')
    : via === 'snmp' ? t('crawl.how.snmp')
      : via === 'reported' ? t('crawl.how.reported')
        : via === 'route' ? t('crawl.how.route')
          : t('crawl.how.seen');
}

/** The sentence behind a short How, where there is more to say than fits a
 *  column: the way out is named by a route, and nobody logged in to it. */
export function howTitle({ via, refused }: Pick<Row, 'via' | 'refused'>): string | undefined {
  if (refused) return t(`crawl.via.${REFUSED[refused]}`);
  return via === 'route' ? t('crawl.via.route') : via === null ? t('crawl.via.seen') : undefined;
}

/** What a row's cell says under a column: what is sorted is what is read. */
export function resultCell(row: Row, key: ResultColumn): string {
  switch (key) {
    case 'name': return row.name;
    case 'kind': return CLASS_LABEL[row.klass];
    case 'address': return row.probeTarget;
    case 'platform': return platformName(row.platform) ?? '';
    case 'how': return howLabel(row);
  }
}

/**
 * Whether a row is one the filter's text asks for: in its name, its
 * address, or its platform as the Platform column names it, without regard
 * to case. What is read in the column is what a person types; the name the
 * platform is kept under finds it too. Nothing typed lets every row through.
 */
export function resultMatches(row: Row, typed: string): boolean {
  const q = typed.trim().toLowerCase();
  if (!q) return true;
  return row.name.toLowerCase().includes(q)
    || row.address.includes(q)
    || resultCell(row, 'platform').toLowerCase().includes(q)
    || (row.platform ?? '').toLowerCase().includes(q);
}

/** The sort after a press on a heading: that column ascending, a second
 *  press descending, a third the run's own order again. */
export function nextResultSort(sort: ResultSort, key: ResultColumn): ResultSort {
  if (sort?.key !== key) return { key, dir: 1 };
  return sort.dir === 1 ? { key, dir: -1 } : null;
}

const quad = (s: string) => {
  const parts = s.trim().split('.');
  if (parts.length !== 4 || !parts.every((p) => /^\d{1,3}$/.test(p))) return null;
  return parts.map(Number);
};

/**
 * The rows in the order a sort asks for. Addresses sort as addresses
 * (192.0.2.9 before 192.0.2.10), everything else as text without regard to
 * case; a row with nothing in the column is last whichever way it is
 * sorted, and rows that tie keep the run's order.
 */
export function sortResultRows(
  rows: readonly Row[],
  sort: ResultSort,
  cell: (row: Row, key: ResultColumn) => string = resultCell,
): readonly Row[] {
  if (!sort) return rows;
  const { key, dir } = sort;
  const compare = (a: string, b: string) => {
    if (key === 'address') {
      const [x, y] = [quad(a), quad(b)];
      if (x && y) {
        for (let i = 0; i < 4; i++) if (x[i] !== y[i]) return x[i]! - y[i]!;
        return 0;
      }
    }
    return a.localeCompare(b, undefined, { numeric: true, sensitivity: 'base' });
  };
  return rows
    .map((row, at) => ({ row, at, text: cell(row, key) }))
    .sort((a, b) => {
      if (!a.text || !b.text) return !a.text && !b.text ? a.at - b.at : !a.text ? 1 : -1;
      return dir * compare(a.text, b.text) || a.at - b.at;
    })
    .map((x) => x.row);
}
