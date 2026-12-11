/**
 * Golden configurations on the page: what the diagram says of each device
 * for matching a group, each device's verdicts found on the diagram, the
 * verdicts in a few words, and the rows a report prints.
 *
 * The judging is Rust's (`corelens-discover/src/baseline.rs`); the verdicts
 * are kept here for the open project, so the Backups tab, the inspector,
 * the Inventory screen and a report read the same ones. Judged again when
 * the Backups tab opens, after each group of a backup run ends, when a
 * golden configuration is saved or deleted, and when a report is made.
 */
import { isBackupOf } from './configSearch';
import { ipc, type BaselineGroupKind, type BaselineVerdict, type DeviceKeys } from './ipc';
import { kept } from './keptState';
import { allNodes } from './pages';
import { useStore, type TopoNode } from '../state/store';
import { t } from '../i18n';

/** The newest verdicts, or null before anything has asked for them. */
export const baselineVerdicts = kept<BaselineVerdict[] | null>(() => null);
/** Why the last judging failed, where it did. */
export const baselineProblem = kept<string | null>(() => null);

type Drawn = { label?: string; role?: string; vendor?: string; site?: string; tags?: string[]; addresses?: { address?: string }[] };

const isDevice = (n: TopoNode) => n.type === 'device';

/**
 * What the diagram says of each drawn device, keyed by the name it is drawn
 * as and by each of its addresses: a backup is filed under what the device
 * calls itself, and its address is what the two have in common. The first
 * drawing to claim a name or an address keeps it. A device with no site of
 * its own is at the project's.
 */
export function groupKeys(nodes: readonly TopoNode[], projectSite: string): Record<string, DeviceKeys> {
  const out: Record<string, DeviceKeys> = {};
  for (const n of nodes) {
    if (!isDevice(n)) continue;
    const d = n.data as Drawn;
    const keys: DeviceKeys = {
      site: d.site?.trim() || projectSite.trim(),
      role: d.role?.trim() ?? '',
      vendor: d.vendor?.trim() ?? '',
      tags: (d.tags ?? []).map((x) => x.trim()).filter(Boolean),
    };
    for (const k of [d.label, ...(d.addresses ?? []).map((a) => a.address)]) {
      const key = k?.trim();
      if (key && !(key in out)) out[key] = keys;
    }
  }
  return out;
}

/** The values the diagram has for one kind of group, for choosing from. */
export function groupChoices(nodes: readonly TopoNode[], kind: BaselineGroupKind): string[] {
  const seen = new Set<string>();
  for (const n of nodes) {
    if (!isDevice(n)) continue;
    const d = n.data as Drawn;
    const values =
      kind === 'site' ? [d.site] : kind === 'role' ? [d.role] : kind === 'vendor' ? [d.vendor] : kind === 'tag' ? (d.tags ?? []) : kind === 'device' ? [d.label] : [];
    for (const v of values) if (v?.trim()) seen.add(v.trim());
  }
  return [...seen].sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
}

/** One ignore pattern a line; blank lines are not patterns. */
export function parseIgnore(text: string): string[] {
  return text.split('\n').map((l) => l.trim()).filter(Boolean);
}

/** A drawn device's verdicts. */
export function verdictsFor(verdicts: readonly BaselineVerdict[], data: Drawn): BaselineVerdict[] {
  return verdicts.filter((v) => isBackupOf(data, v.device, v.address));
}

/** When a configuration was taken, in milliseconds: a backup's stamp is
 *  this computer's local time, a collection's is already milliseconds. */
export function takenMs(v: Pick<BaselineVerdict, 'source' | 'taken'>): number {
  if (v.source === 'collection') return Number(v.taken) || 0;
  const m = /^(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})(\d{2})$/.exec(v.taken);
  return m ? new Date(+m[1]!, +m[2]! - 1, +m[3]!, +m[4]!, +m[5]!, +m[6]!).getTime() : 0;
}

/** For each golden configuration, the verdict on the newest configuration
 *  of the device, whether from a backup or a collection. In the order the
 *  verdicts came. */
export function newestPerBaseline(verdicts: readonly BaselineVerdict[]): BaselineVerdict[] {
  const best = new Map<string, BaselineVerdict>();
  for (const v of verdicts) {
    const key = `${v.baselineId}\u0000${v.device}`;
    const had = best.get(key);
    if (!had || takenMs(v) > takenMs(had)) best.set(key, v);
  }
  const chosen = new Set(best.values());
  return verdicts.filter((v) => chosen.has(v));
}

/** Whether a verdict found the configuration as its golden one has it. */
export const matches = (v: Pick<BaselineVerdict, 'missingCount' | 'extraCount'>) => v.missingCount === 0 && v.extraCount === 0;

/** "2 missing, 1 extra", or "Matches". */
export function differences(v: Pick<BaselineVerdict, 'missingCount' | 'extraCount'>): string {
  if (matches(v)) return t('baselines.matches');
  return [
    v.missingCount > 0 ? t('baselines.missing', { count: v.missingCount }) : '',
    v.extraCount > 0 ? t('baselines.extra', { count: v.extraCount }) : '',
  ].filter(Boolean).join(', ');
}

/** One device's verdicts in a few words, the newest of each golden
 *  configuration: "Access: 2 missing, 1 extra; matches Every device". */
export function baselineSummary(verdicts: readonly BaselineVerdict[]): string {
  return newestPerBaseline(verdicts)
    .map((v, i) => {
      if (!matches(v)) return t('baselines.summaryDiffers', { name: v.baselineName, differences: differences(v) });
      const said = t('baselines.summaryMatches', { name: v.baselineName });
      return i === 0 ? said : said.charAt(0).toLowerCase() + said.slice(1);
    })
    .join('; ');
}

const pad = (n: number) => String(n).padStart(2, '0');
const local = (ms: number) => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
};

/** Most differing lines a report prints under one device. */
export const REPORT_LINES = 40;

export interface BaselineReportRow {
  device: string;
  baseline: string;
  source: string;
  taken: string;
  result: string;
  /** The differing lines, `-` missing and `+` extra, each with its stanza. */
  lines: string[];
  /** Lines not printed. */
  more: number;
}

/** The report's rows: the newest verdict of each device and golden
 *  configuration, the ones that differ first. Every line in them was
 *  scrubbed of secrets before it was compared. */
export function reportRows(verdicts: readonly BaselineVerdict[]): BaselineReportRow[] {
  const line = (sign: string, l: { text: string; section: string[] }) => `${sign} ${[...l.section, l.text].join(' › ')}`;
  return newestPerBaseline(verdicts)
    .slice()
    .sort((a, b) => Number(matches(a)) - Number(matches(b)) || a.device.localeCompare(b.device, undefined, { numeric: true }) || a.baselineName.localeCompare(b.baselineName))
    .map((v) => {
      const all = [...v.missing.map((l) => line('-', l)), ...v.extra.map((l) => line('+', l))];
      return {
        device: v.device,
        baseline: v.baselineName,
        source: t(v.source === 'backup' ? 'baselines.fromBackup' : 'baselines.fromCollection'),
        taken: takenMs(v) ? local(takenMs(v)) : '',
        result: differences(v),
        lines: all.slice(0, REPORT_LINES),
        more: v.missingCount + v.extraCount - Math.min(all.length, REPORT_LINES),
      };
    });
}

let asking: Promise<BaselineVerdict[]> | null = null;

/** Judges every device now, from what the diagram says of it, and keeps the
 *  verdicts for the open project. A call while one is running waits for it. */
export function judgeBaselinesNow(): Promise<BaselineVerdict[]> {
  if (asking) return asking;
  const st = useStore.getState();
  const keys = groupKeys(allNodes(st.doc), st.meta?.site ?? '');
  asking = ipc
    .judgeBaselines(keys)
    .then((v) => {
      baselineVerdicts.set(v);
      baselineProblem.set(null);
      return v;
    })
    .catch((e: unknown) => {
      baselineProblem.set(e instanceof Error ? e.message : String(e));
      return baselineVerdicts.get() ?? [];
    })
    .finally(() => {
      asking = null;
    });
  return asking;
}
