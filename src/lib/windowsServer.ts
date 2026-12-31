/**
 * Which devices of a diagram may be Windows servers.
 *
 * Corelens signs in to a Windows server over SSH, through the server's
 * own OpenSSH service, with the login saved for Windows servers. Nothing
 * here chooses a login or a port: the device's own SSH port and its saved
 * login are read where the logins are kept.
 */

/** The kinds a device is drawn as that a Windows server may be. */
const SERVER_TYPES: ReadonlySet<string> = new Set(['server', 'vm', 'vm-host', 'application', 'database']);

/** Whether a device is drawn as a server of some kind, which a Windows
 *  server is; a switch or a firewall is not. */
export function drawnAsServer(deviceType: string): boolean {
  return SERVER_TYPES.has(deviceType);
}

/**
 * Whether a device's inspector says how a Windows server is reached.
 *
 * A switch, a firewall or an access point is no Windows server, and the
 * text has no place on it. It is shown where the device is drawn as a
 * server of some kind, and where the device's own login is one saved for
 * Windows (`ownLoginKind`, the kind of the saved login the device names,
 * when that is known).
 */
export function showsWindowsServer(device: { deviceType: string; ownLoginKind?: string | null }): boolean {
  return device.ownLoginKind === 'windows' || SERVER_TYPES.has(device.deviceType);
}
