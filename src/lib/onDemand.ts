/**
 * What the page loads only when it is first wanted, so the start-up script
 * does not carry it: the user guide's text, the release notes' text and the
 * YAML library. Each is part of the app's own files, so loading it needs no
 * network; the first use waits for it once and every later one has it at
 * hand.
 */

type YamlModule = typeof import('yaml');

let yamlModule: Promise<YamlModule> | null = null;
let guideText: Promise<string> | null = null;
let notesText: Promise<string> | null = null;

/** A load that failed is tried again next time rather than kept. */
function once<T>(load: () => Promise<T>, keep: (p: Promise<T> | null) => void): Promise<T> {
  const p = load();
  keep(p);
  p.catch(() => keep(null));
  return p;
}

/** The `yaml` package. */
export function loadYaml(): Promise<YamlModule> {
  return yamlModule ?? once(() => import('yaml'), (p) => { yamlModule = p; });
}

/** `docs/USER_GUIDE.md`, as text. */
export function loadGuide(): Promise<string> {
  return guideText ?? once(() => import('../../docs/USER_GUIDE.md?raw').then((m) => m.default), (p) => { guideText = p; });
}

/** `docs/RELEASE-NOTES.md`, as text. */
export function loadReleaseNotes(): Promise<string> {
  return notesText ?? once(() => import('../../docs/RELEASE-NOTES.md?raw').then((m) => m.default), (p) => { notesText = p; });
}
