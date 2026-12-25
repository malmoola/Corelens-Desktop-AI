/**
 * The page's side of searching every device's newest configuration: which
 * drawn devices a result names, and the result split into the devices with
 * the line and those without it.
 *
 * Pure, so it is tested without a panel.
 */
import type { ConfigSearchDevice, ConfigSearchResult } from './ipc';
import type { ProjectDocument } from '../state/store';
import { standsForDevice } from './deviceKind';

/**
 * The folder a device's backups are filed under, made from its name the way
 * the backup writer makes it: letters, digits, dot, dash and underscore are
 * kept, every other run of characters is one dash, and dashes and dots at
 * either end go.
 */
export function folderName(name: string): string {
  let out = '';
  let lastDash = false;
  for (const ch of name.trim()) {
    if (/^[A-Za-z0-9._-]$/.test(ch)) {
      out += ch;
      lastDash = false;
    } else if (!lastDash && out) {
      out += '-';
      lastDash = true;
    }
  }
  return out.replace(/^[-.]+|[-.]+$/g, '');
}

type Drawn = { label?: string; addresses?: { address?: string }[] };

/** A backup's device name, and the address a shared folder adds to it as
 *  `Name (192.0.2.1)`. */
function nameAndAddress(device: string, address: string | null | undefined): { name: string; address: string } {
  const m = /^(.*) \(([^()]+)\)$/.exec(device);
  return m ? { name: m[1]!, address: address ?? m[2]! } : { name: device, address: address ?? '' };
}

/** Whether a drawn device is the one a backup is of: by its name as drawn,
 *  by the folder that name makes, or by any of its addresses. */
export function isBackupOf(data: Drawn, device: string, address?: string | null): boolean {
  const want = nameAndAddress(device, address);
  const label = (data.label ?? '').trim();
  if (label) {
    if (label.toLowerCase() === want.name.toLowerCase()) return true;
    if (folderName(label).toLowerCase() === want.name.toLowerCase()) return true;
  }
  return Boolean(want.address) && (data.addresses ?? []).some((a) => a.address?.trim() === want.address);
}

/**
 * The drawn devices a list of backed-up devices names, as the canvas can
 * select them: on one page. The page in view when any of them is on it,
 * otherwise the page with the most. `found` counts the backed-up devices
 * drawn anywhere.
 */
export function nodesForBackupDevices(
  doc: Pick<ProjectDocument, 'pages' | 'activePageId'>,
  devices: { device: string; address?: string | null }[],
): { pageId: string | null; ids: string[]; found: number } {
  const per = doc.pages.map((p) => ({
    id: p.id,
    ids: p.nodes.filter((n) => standsForDevice(n) && devices.some((d) => isBackupOf(n.data as Drawn, d.device, d.address))).map((n) => n.id),
  }));
  const found = devices.filter((d) => doc.pages.some((p) => p.nodes.some((n) => standsForDevice(n) && isBackupOf(n.data as Drawn, d.device, d.address)))).length;
  const here = per.find((p) => p.id === doc.activePageId && p.ids.length > 0);
  const best = here ?? per.reduce<(typeof per)[number] | null>((a, b) => (b.ids.length > (a?.ids.length ?? 0) ? b : a), null);
  return best ? { pageId: best.id, ids: best.ids, found } : { pageId: null, ids: [], found: 0 };
}

/** The devices with the line, the devices without it, and how many lines matched. */
export function searchSummary(r: ConfigSearchResult): { withIt: ConfigSearchDevice[]; without: ConfigSearchDevice[]; lines: number } {
  return {
    withIt: r.devices.filter((d) => d.count > 0),
    without: r.devices.filter((d) => d.count === 0),
    lines: r.devices.reduce((n, d) => n + d.count, 0),
  };
}
