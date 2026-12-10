/**
 * The release a device runs, from what it reported: the word after
 * "Version" where the text has one (`..., Version 15.2(7)E3, RELEASE ...`
 * gives `15.2(7)E3`), otherwise the text itself, trimmed. Two devices on
 * one build report the same line, so the whole text still compares equal
 * where no version word is found. Nothing here says which of two releases
 * is newer: that depends on each vendor's numbering.
 */
export function releaseOf(software: string): string {
  const s = software.trim();
  const m = /\bversion\s+([^\s,;]+)/i.exec(s);
  return m ? m[1]! : s;
}
