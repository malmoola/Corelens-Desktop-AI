/**
 * What the device actions act on when several devices are selected.
 *
 * A right-click on one of several selected devices, and the inspector of a
 * selection, offer Diagnose, the advisory check, Ask AI and SSH for all of
 * them. This is what "all of them" means for each: which of the selected
 * objects are devices at all, the names a diagnosis is asked by, the words
 * a question is about, and which SSH sessions open.
 */
import { placeText } from './devicePort';
import { SHAPE_DEVICE_TYPES, type DeviceNodeData } from '../types/domain';
import { planSsh } from './sshLaunch';

export interface PickedDevice {
  id: string;
  data: DeviceNodeData;
}

/**
 * The devices among what is selected. A note is not one, and neither is a
 * box, a zone or a line of text, which are drawn as devices and are nothing
 * a session could be opened on.
 */
export function devicesAmong(nodes: readonly { id: string; type?: string; data: unknown }[]): PickedDevice[] {
  const out: PickedDevice[] = [];
  for (const n of nodes) {
    if (n.type !== 'device') continue;
    const data = n.data as DeviceNodeData;
    if (SHAPE_DEVICE_TYPES.has(data.deviceType)) continue;
    out.push({ id: n.id, data });
  }
  return out;
}

/** The names a diagnosis of these devices is asked by: each once, in the
 *  order they are drawn, and none for a device nobody named. */
export function diagnoseNames(devices: readonly PickedDevice[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const d of devices) {
    const name = String(d.data.label ?? '').trim();
    if (!name || seen.has(name)) continue;
    seen.add(name);
    out.push(name);
  }
  return out;
}

/** How many SSH sessions one click opens at most. A selection can be a
 *  whole site; a tab for each of forty devices is nothing anybody meant. */
export const MAX_SSH_AT_ONCE = 8;

export interface SshBatch {
  /** The devices a session is opened on, in the order they are drawn. */
  open: PickedDevice[];
  /** Devices that could be opened and are past the limit. */
  over: number;
  /** Devices with no address, or with no login of their own or the
   *  project's: a login typed into the Connect form is for one device. */
  noLogin: number;
}

/**
 * Which of the selected devices a session is opened on.
 *
 * Only a device with an address and a saved login, each address once (a
 * device drawn on the page twice is one device), and no more than the
 * limit. What is left out is counted, so the person is told.
 */
export function sshBatch(devices: readonly PickedDevice[], projectSsh?: string, limit = MAX_SSH_AT_ONCE): SshBatch {
  const ready: PickedDevice[] = [];
  const seen = new Set<string>();
  let noLogin = 0;
  for (const d of devices) {
    const plan = planSsh(d.data, projectSsh);
    if (!plan.ok) {
      noLogin += 1;
      continue;
    }
    // Two boxes can answer on one address, each on its own port.
    const place = placeText(plan.address, plan.port);
    if (seen.has(place)) continue;
    seen.add(place);
    ready.push(d);
  }
  return { open: ready.slice(0, limit), over: Math.max(0, ready.length - limit), noLogin };
}
