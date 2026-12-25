/**
 * A TCP port as typed into a form: a whole number from 1 to 65535, or
 * nothing usable. An empty field is not a port, so it is never quietly
 * read as the protocol's own.
 */
export function typedPort(text: string): number | null {
  const s = text.trim();
  if (!/^\d{1,5}$/.test(s)) return null;
  const n = Number(s);
  return n >= 1 && n <= 65_535 ? n : null;
}
