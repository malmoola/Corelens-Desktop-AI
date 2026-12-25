/**
 * Where-is, Tracert and Path check answers as CSV, the way the other
 * tables export: one header row, one row per thing shown, through `toCsv`,
 * whose cells are quoted as RFC 4180 asks and never start with a character
 * a spreadsheet would run as a formula. A MAC table, a hop's reverse name
 * and a device's own description are all text a device chose, so this is
 * not hypothetical. Pure, so the shape is tested without a network.
 */
import { toCsv } from './csv';
import type { QueryAnswer, TracerouteHopDto } from './ipc';
import type { WhereHit } from './whereIs';

/** A crawl's where-is hits, the columns the panel shows and why each matched. */
export function whereIsCsv(hits: readonly WhereHit[]): string {
  const rows: unknown[][] = [['What', 'Address', 'MAC', 'Seen by', 'Port', 'Shared port', 'VLAN', 'Maker', 'Crawled device', 'Matched on']];
  for (const h of hits) {
    rows.push([
      h.hostname ?? (h.isDevice ? h.seenBy : ''),
      h.address ?? '',
      h.mac ?? '',
      h.isDevice ? '' : h.seenBy,
      h.port,
      h.sharedPort ? `yes (${h.portPopulation})` : '',
      h.vlan ?? '',
      h.vendor ?? '',
      h.isDevice ? 'yes' : '',
      h.matchedOn,
    ]);
  }
  return toCsv(rows);
}

/** What a collection run said: each fact with the command and time behind
 *  it. `cite` is how a citation reads in the panel, `run` the run's name. */
export function locateCsv(answer: QueryAnswer, cite: (c: QueryAnswer['facts'][number]['cites'][number]) => string, run: string): string {
  const rows: unknown[][] = [['Device', 'Port', 'VLAN', 'Likeliest', 'Says', 'Evidence', 'Handles', 'Run']];
  for (const f of answer.facts) {
    rows.push([
      f.device,
      f.fields.port ?? f.fields.interface ?? f.fields.localPort ?? '',
      f.fields.vlan ?? '',
      f.likeliest ? 'yes' : '',
      f.says,
      f.cites.map(cite).join('; '),
      f.cites.map((c) => c.handle).join(' '),
      run,
    ]);
  }
  return toCsv(rows);
}

/** One row per probe group of each hop, as the table shows them: the
 *  address that answered, its times, the crawled device it belongs to and
 *  whether it changed since the last trace to the same target. */
export function tracertCsv(
  hops: readonly TracerouteHopDto[],
  deviceOf: (host: string) => string | null,
  changed: ReadonlySet<number>,
): string {
  const rows: unknown[][] = [['Hop', 'Address', 'RTT ms', 'Device', 'Changed']];
  for (const hop of hops) {
    const groups: { host: string | null; rtts: (number | null)[] }[] = [];
    for (const p of hop.probes) {
      const last = groups[groups.length - 1];
      if (last && last.host === p.host) last.rtts.push(p.rttMs);
      else groups.push({ host: p.host, rtts: [p.rttMs] });
    }
    for (const g of groups) {
      rows.push([
        hop.hop,
        g.host ?? '*',
        g.rtts.map((r) => (r == null ? '*' : String(r))).join(' '),
        g.host ? (deviceOf(g.host) ?? '') : '',
        changed.has(hop.hop) ? 'yes' : '',
      ]);
    }
  }
  return toCsv(rows);
}

export interface PathCheckExport {
  from: string;
  to: string;
  protocol: string;
  port: number | null;
  /** `null` where the check was never made. */
  ok: boolean | null;
  detail: string;
  /** The path the diagram draws between them, device by device. */
  hops: readonly { device: string; status: string; linkAfter: string | null }[];
}

/** The check and its verdict, then the drawn path hop by hop. */
export function pathCheckCsv(c: PathCheckExport): string {
  const rows: unknown[][] = [
    ['From', 'To', 'Protocol', 'Port', 'Result', 'Detail'],
    [c.from, c.to, c.protocol, c.port ?? '', c.ok === null ? 'not checked' : c.ok ? 'reachable' : 'not reachable', c.detail],
  ];
  if (c.hops.length > 0) {
    rows.push([]);
    rows.push(['Step', 'Device', 'Device status', 'Link to next']);
    c.hops.forEach((h, i) => rows.push([i + 1, h.device, h.status, h.linkAfter ?? '']));
  }
  return toCsv(rows);
}
