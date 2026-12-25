/**
 * A file of links, matched to what is drawn.
 *
 * A row names its two ends; a link is added where both are drawn on the
 * page, by name, whatever the capitals. Every row read is either added or
 * left out, and the two counts say so: the rows left out used to be counted
 * as the different names that were missing, so a file of 654 rows was said
 * to have "638 skipped" and sixteen rows were nowhere.
 */
import { t } from '../i18n';
import type { LinkCsvRow, NodeCsvRow } from './csv';
import { isContainer, isDevice } from './deviceKind';
import { chooseHandles } from './routeLinks';
import type { TopoEdge, TopoNode } from '../state/store';
import type { LinkData } from '../types/domain';

export interface MatchedLinks {
  /** The rows whose two ends are both on the page, with the ids they are drawn under. */
  matched: { row: LinkCsvRow; source: string; target: string }[];
  /** How many rows were left out: each names an end nobody drew. */
  skipped: number;
  /** The names asked for and not found, each once, in the order they were met. */
  missing: string[];
}

const key = (name: string) => name.trim().toLowerCase();

/** The id each device on a page is drawn under, by its name in lower case. */
export function idsByName(devices: readonly { id: string; label: unknown }[]): Map<string, string> {
  return new Map(devices.map((d) => [key(String(d.label ?? '')), d.id]));
}

/**
 * What a link read from a file may end on, by name: everything drawn as a
 * device is, a cloud, a box and a section as well as a switch. The export
 * of a page's devices and links lists a shape as a row and writes the links
 * drawn to it, and that file is read back here: matched against devices
 * alone, the link from a router to the cloud it reaches was left out of
 * the diagram it had been written from.
 *
 * Where two things have one name, the link ends on the device before a
 * shape, and on a shape before a section or a boundary: a site's frame is
 * named for the site, and a device in it may be too.
 */
export function linkEndsByName(nodes: readonly { id: string; type?: string; data?: unknown }[]): Map<string, string> {
  const rank = (n: { type?: string; data?: unknown }) => (isDevice(n) ? 2 : isContainer(n) ? 0 : 1);
  const drawn = nodes.filter((n) => n.type === 'device');
  // The least likely first: a later entry of one name takes its place.
  const ordered = [0, 1, 2].flatMap((r) => drawn.filter((n) => rank(n) === r));
  return idsByName(ordered.map((n) => ({ id: n.id, label: (n.data as { label?: unknown } | null | undefined)?.label })));
}

/** `rowIds`: the ids the devices of the same file were drawn under, by their
 *  rows, for links that say which row an end is (`UplinkRow`). */
export function matchLinkRows(rows: readonly (LinkCsvRow | UplinkRow)[], ids: ReadonlyMap<string, string>, rowIds: readonly string[] = []): MatchedLinks {
  const matched: MatchedLinks['matched'] = [];
  const missing = new Map<string, string>();
  let skipped = 0;
  for (const row of rows) {
    const at = row as Partial<UplinkRow>;
    const source = rowIds[at.sourceRow ?? -1] ?? ids.get(key(row.source));
    const target = rowIds[at.targetRow ?? -1] ?? ids.get(key(row.target));
    if (source && target) {
      matched.push({ row, source, target });
      continue;
    }
    skipped += 1;
    for (const [id, name] of [[source, row.source], [target, row.target]] as const) {
      if (!id && !missing.has(key(name))) missing.set(key(name), name.trim());
    }
  }
  return { matched, skipped, missing: [...missing.values()] };
}

/**
 * The link a row makes between the two things it names. Its sides are the
 * ones that face each other where the two stand, as they are for every link
 * a discovery draws: a link kept to its sides later stays as it is drawn,
 * and one whose far device stands above does not turn round to leave by the
 * bottom. Its look is left to the page's own link style.
 */
export function linkFromRow(r: LinkCsvRow, source: TopoNode, target: TopoNode, id: string): TopoEdge {
  const data: Partial<LinkData> = {
    sourcePortLabel: r.sourcePort,
    targetPortLabel: r.targetPort,
    label: r.label,
    enabled: true,
    maintenance: false,
    healthRule: { type: r.healthRule },
  };
  return { id, source: source.id, target: target.id, ...chooseHandles(source, target), type: 'live', data } as TopoEdge;
}

/** One cable a "Connects to" cell names: the far device as the cell writes
 *  it, and the port at each end where the cell gives them. */
interface Uplink {
  target: string;
  port: string;
  farPort: string;
}

/** What stands between the devices of a list written in one cell. */
const BETWEEN = /\s*,\s*|\s+\/\s+|\s+and\s+|\s*&\s*|\s+\+\s+|\s*\n\s*/i;

/** Whether a text reads as a port's name and not as more words: one word
 *  with a letter or a slash and a number in it, after "port" or the like if
 *  need be, and its members in brackets. */
function portLike(text: string): boolean {
  const m = /^((?:(?:port|slot|unit|module|interface|ethernet)\s+)*)([^\s,;]*\d[^\s,;]*)(?:\s*\([^)]*\))?$/i.exec(text);
  if (m) return m[1] !== '' || /[a-z/]/i.test(m[2]!);
  return /^(?:mgmt|management|console|aux)$/i.test(text);
}

/**
 * What one part of a "Connects to" cell names, or null where it names no
 * device there is. `unread` is what it names beside those: something there is
 * no device for, which is said and not dropped.
 *
 * The form the application writes, "port to device port", is read before a
 * bare name, since a port may be called what some device is. What follows a
 * bare name has to look like a port: the first word of "Core switch room 2"
 * may be a device, and the rest of it is no port of that one. Several
 * devices in one part, "SW-1 / SW-2" or "SW-1 and SW-2", are each read.
 */
function readPart(part: string, known: (name: string) => boolean): { links: Uplink[]; unread: string[] } | null {
  const only = (u: Uplink) => ({ links: [u], unread: [] });
  if (known(part)) return only({ target: part, port: '', farPort: '' });
  /** The device a text starts with, the longest name that fits, and what is
   *  left after it. */
  const starting = (text: string): { target: string; rest: string } | null => {
    const words = text.trim().split(/\s+/);
    for (let n = words.length; n > 0; n -= 1) {
      const target = words.slice(0, n).join(' ');
      if (known(target)) return { target, rest: words.slice(n).join(' ') };
    }
    return null;
  };
  /** "port to device port": the first "to" with a device after it. */
  const written = (strict: boolean): Uplink | null => {
    for (const m of part.matchAll(/\sto\s+/gi)) {
      const far = starting(part.slice(m.index + m[0].length));
      if (!far) continue;
      const port = part.slice(0, m.index).trim();
      if (strict && ((far.rest && !portLike(far.rest)) || (BETWEEN.test(port) && port.split(BETWEEN).some(known)))) return null;
      if (/^(?:and\b|to\b|[,&/+])/i.test(far.rest)) return null;
      return { target: far.target, port, farPort: far.rest };
    }
    return null;
  };
  const plain = written(true);
  if (plain) return only(plain);
  const pieces = part.split(BETWEEN).filter(Boolean);
  const read = pieces.length > 1 ? pieces.map((p) => readPart(p, known)) : [];
  const all = () => ({ links: read.flatMap((r) => r?.links ?? []), unread: read.flatMap((r, i) => r?.unread ?? [pieces[i]!]) });
  if (read.length > 0 && read.every((r) => r && r.unread.length === 0)) return all();
  const slashed = part.split('/').map((p) => p.trim());
  if (slashed.length > 1 && slashed.every(known)) return { links: slashed.map((target) => ({ target, port: '', farPort: '' })), unread: [] };
  const loose = written(false);
  if (loose) return only(loose);
  const bare = starting(part);
  if (bare && portLike(bare.rest) && !known(bare.rest)) return only({ target: bare.target, port: '', farPort: bare.rest });
  return read.some(Boolean) ? all() : null;
}

/** Every cable a "Connects to" cell names. A cell that is a name is that
 *  name, whatever is in it; the application's own as-built file parts the
 *  cables of a device with semicolons. */
function uplinksIn(cell: string, known: (name: string) => boolean): { links: Uplink[]; unread: string[] } {
  if (known(cell)) return { links: [{ target: cell, port: '', farPort: '' }], unread: [] };
  const out: { links: Uplink[]; unread: string[] } = { links: [], unread: [] };
  for (const part of cell.split(';').map((p) => p.trim()).filter(Boolean)) {
    const got = readPart(part, known);
    out.links.push(...(got?.links ?? []));
    out.unread.push(...(got?.unread ?? [part]));
  }
  // Nothing of it read: the cell as it is written.
  return out.links.length > 0 ? out : { links: [], unread: [cell] };
}

/** A link a device sheet asks for. Its ends are the sheet's own rows where
 *  they are among them, by number: a name may be on several. */
export interface UplinkRow extends LinkCsvRow {
  sourceRow: number;
  targetRow?: number;
}

export interface UplinkRows {
  links: UplinkRow[];
  /** How many of the sheet's rows name a device there is, and how many name
   *  something that is neither in the file nor on the page. */
  named: number;
  unnamed: number;
}

/**
 * The links a sheet's "Connects to" column asks for: from each row to the
 * devices it names, among the sheet's own and those on the page. A file
 * that lists each device's cables has every cable twice, once from each end,
 * and it is one link. What a cell names that is nowhere keeps a row of its
 * own as it is written, so that what is left out can be said.
 *
 * A name may be on several rows: the as-built file lists every page of a
 * project, and a copied page has the names of the page it was copied from.
 * A row's cables are to the devices of its own page; of several there, to
 * the one whose own cell tells the same cable.
 */
export function uplinkRows(rows: readonly NodeCsvRow[], drawn: Iterable<string>): UplinkRows {
  const onPage = new Map([...drawn].map((name) => [key(name), name.trim()]));
  const byName = new Map<string, number[]>();
  rows.forEach((r, i) => {
    const list = byName.get(key(r.name));
    if (list) list.push(i);
    else byName.set(key(r.name), [i]);
  });
  const known = (name: string) => name.trim() !== '' && (byName.has(key(name)) || onPage.has(key(name)));
  const cells = rows.map((r) => (r.uplink?.trim() ? uplinksIn(r.uplink.trim(), known) : null));
  const pageOf = (i: number) => key(rows[i]!.page ?? '');
  /** The row a cable told by row `i` goes to: undefined for a device drawn on
   *  the page already, null for the row itself. */
  const farRow = (i: number, u: Uplink): number | null | undefined => {
    const named = byName.get(key(u.target));
    if (!named) return undefined;
    const beside = named.filter((j) => pageOf(j) === pageOf(i));
    const there = (beside.length > 0 ? beside : named).filter((j) => j !== i);
    if (there.length < 2) return there[0] ?? null;
    const back = there.filter((j) => cells[j]?.links.some((v) => key(v.target) === key(rows[i]!.name) && key(v.port) === key(u.farPort) && key(v.farPort) === key(u.port)));
    if (back.length === 0) return there[there.length - 1]!;
    // Several of one name tell the same cable as several of the other do:
    // the first is taken with the first.
    const twins = byName.get(key(rows[i]!.name))!.filter((j) => pageOf(j) === pageOf(i));
    return back[Math.min(twins.indexOf(i), back.length - 1)]!;
  };
  const out: UplinkRows = { links: [], named: 0, unnamed: 0 };
  // How often each cable has been told, by each of its ends: two cables
  // with no ports named are told twice by either, and are two.
  const told = new Map<string, Map<string, number>>();
  rows.forEach((r, i) => {
    const cell = cells[i];
    if (!cell) return;
    const row = (target: string, sourcePort: string, targetPort: string, targetRow?: number): UplinkRow => ({
      source: r.name, target, sourcePort, targetPort, label: '', healthRule: 'both-endpoints', sourceRow: i, ...(targetRow === undefined ? {} : { targetRow }),
    });
    if (cell.unread.length > 0) {
      out.unnamed += 1;
      out.links.push(...cell.unread.map((u) => row(u, '', '')));
    }
    const found = cell.links.map((u) => ({ u, far: farRow(i, u) })).filter(({ far }) => far !== null);
    if (found.length === 0) return;
    out.named += 1;
    const me = `row ${i}`;
    for (const { u, far } of found) {
      const them = typeof far === 'number' ? `row ${far}` : key(u.target);
      const cable = [JSON.stringify([me, key(u.port)]), JSON.stringify([them, key(u.farPort)])].sort().join(' ');
      const by = told.get(cable) ?? new Map<string, number>();
      told.set(cable, by);
      const times = (by.get(me) ?? 0) + 1;
      by.set(me, times);
      if ((by.get(them) ?? 0) < times) out.links.push(row(typeof far === 'number' ? rows[far]!.name : (onPage.get(key(u.target)) ?? u.target), u.port, u.farPort, far ?? undefined));
    }
  });
  return out;
}

/** How many of the missing names are spelled out before the rest are counted. */
const NAMED = 3;

/** What the import says it did: the links added, the rows left out and why. */
export function linksImportedSaid(added: number, found: Pick<MatchedLinks, 'skipped' | 'missing'>): string {
  const said = [t('csvImportPanel.linksAdded', { count: added })];
  if (found.skipped > 0) {
    const named = found.missing.slice(0, NAMED).map((n) => `"${n}"`).join(', ');
    const rest = found.missing.length - NAMED;
    const names = rest > 0 ? `${named} ${t('csvImportPanel.otherNames', { count: rest })}` : named;
    said.push(t('csvImportPanel.rowsSkipped', { count: found.skipped, names }));
  }
  return said.join(' ');
}
