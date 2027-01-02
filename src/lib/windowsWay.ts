/**
 * How each Windows server of a project is reached: over SSH, unless WinRM
 * was chosen for that one server in its inspector.
 *
 * The choice is the project setting `windowsWinRmServers`, a JSON object of
 * addresses kept on this computer. It is no part of the project's document,
 * so nothing that edits or imports a diagram can change it.
 */
export type WindowsWay = 'ssh' | 'https' | 'http';

const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

function kept(setting: string | null | undefined): [string, 'https' | 'http'][] {
  if (!setting) return [];
  try {
    const all: unknown = JSON.parse(setting);
    if (typeof all !== 'object' || all === null || Array.isArray(all)) return [];
    return Object.entries(all).filter((e): e is [string, 'https' | 'http'] => e[1] === 'https' || e[1] === 'http');
  } catch {
    return [];
  }
}

/** How the server at `address` is reached; SSH where nothing readable says otherwise. */
export function wayOf(setting: string | null | undefined, address: string): WindowsWay {
  return kept(setting).find(([a]) => same(a, address))?.[1] ?? 'ssh';
}

/** The setting with the server at `address` reached `way`; null where every server is reached over SSH. */
export function withWay(setting: string | null | undefined, address: string, way: WindowsWay): string | null {
  const next = kept(setting).filter(([a]) => !same(a, address));
  if (way !== 'ssh' && address.trim() !== '') next.push([address.trim(), way]);
  return next.length > 0 ? JSON.stringify(Object.fromEntries(next)) : null;
}
