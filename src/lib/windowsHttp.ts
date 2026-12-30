/**
 * The Windows servers of a project that may be reached over unencrypted
 * HTTP.
 *
 * Corelens signs in to a Windows server over HTTPS and checks its
 * certificate. HTTP is for a server a person allowed it for, one server at
 * a time, by its address. The list is the project setting
 * `windowsHttpServers`, a JSON list of addresses kept on this computer: it
 * is not part of the project's document, so nothing that edits or imports
 * a diagram can add to it. Only the device's inspector writes it.
 */

/** The addresses listed, trimmed; nothing where the setting cannot be read. */
export function httpServers(setting: string | null | undefined): string[] {
  if (!setting) return [];
  try {
    const list: unknown = JSON.parse(setting);
    if (!Array.isArray(list)) return [];
    return list.filter((a): a is string => typeof a === 'string').map((a) => a.trim()).filter((a) => a !== '');
  } catch {
    return [];
  }
}

const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

/** Whether HTTP is allowed for the server at `address`. */
export function httpAllowed(setting: string | null | undefined, address: string): boolean {
  return address.trim() !== '' && httpServers(setting).some((a) => same(a, address));
}

/** The setting with `address` allowed or not; null where nothing is left. */
export function withHttp(setting: string | null | undefined, address: string, allowed: boolean): string | null {
  const others = httpServers(setting).filter((a) => !same(a, address));
  const next = allowed && address.trim() !== '' ? [...others, address.trim()] : others;
  return next.length > 0 ? JSON.stringify(next) : null;
}

/** The kinds a device is drawn as that a Windows server may be. */
const SERVER_TYPES: ReadonlySet<string> = new Set(['server', 'vm', 'vm-host', 'application', 'database']);

/** Whether a device is drawn as a server of some kind, which a Windows
 *  server is; a switch or a firewall is not. */
export function drawnAsServer(deviceType: string): boolean {
  return SERVER_TYPES.has(deviceType);
}

/**
 * Whether a device's inspector shows how a Windows server is reached.
 *
 * A switch, a firewall or an access point is no Windows server, and the
 * choice has no place on it. It is shown where the device is drawn as a
 * server of some kind, where the device's own login is one saved for
 * Windows (`ownLoginKind`, the kind of the saved login the device names,
 * when that is known), and always where HTTP is already allowed for the
 * device's address, so that what was switched on can be switched off.
 */
export function showsWindowsTransport(device: { deviceType: string; ownLoginKind?: string | null; allowed: boolean }): boolean {
  return device.allowed || device.ownLoginKind === 'windows' || SERVER_TYPES.has(device.deviceType);
}
