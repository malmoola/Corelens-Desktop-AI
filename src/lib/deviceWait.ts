/**
 * How long a slow device is waited for while Corelens signs in, in seconds:
 * one preference of this computer, chosen in Settings and in Discover, used
 * by every SSH session. The app holds what is stored to the same range.
 */
import { useSyncExternalStore } from 'react';
import { ipc } from './ipc';

export const DEVICE_WAIT_DEFAULT = 30;
export const DEVICE_WAIT_CHOICES = [15, 30, 60, 120, 180] as const;

/** The stored preference as one of the choices, or the default. */
export function deviceWaitOf(text: string | null | undefined): number {
  const n = Number(text);
  return DEVICE_WAIT_CHOICES.find((c) => c === n) ?? DEVICE_WAIT_DEFAULT;
}

let current = DEVICE_WAIT_DEFAULT;
const watchers = new Set<() => void>();
const tell = (n: number) => {
  current = n;
  watchers.forEach((w) => w());
};

/** Reads what is stored. */
export async function loadDeviceWait(): Promise<void> {
  tell(deviceWaitOf((await ipc.getSettings()).deviceWaitSecs));
}

/** Chooses and stores it; the default is stored as nothing. A choice that
 *  could not be kept is taken back and the reason thrown. */
export async function setDeviceWait(n: number): Promise<void> {
  const before = current;
  tell(n);
  try {
    await ipc.setSetting('deviceWaitSecs', n === DEVICE_WAIT_DEFAULT ? null : String(n));
  } catch (e) {
    tell(before);
    throw e;
  }
}

/** The one value, the same wherever it is shown. */
export function useDeviceWait(): number {
  return useSyncExternalStore((w) => { watchers.add(w); return () => { watchers.delete(w); }; }, () => current);
}
