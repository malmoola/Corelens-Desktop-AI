/**
 * The guide, the release notes and the YAML library stay out of the
 * start-up script: a static import anywhere in the page puts them back in
 * it, so this fails on the next one.
 */
import { readdirSync, statSync } from 'fs';
import { join } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

import { loadGuide, loadReleaseNotes, loadYaml } from './onDemand';
import { readText } from './sourceText.fixture';

const src = fileURLToPath(new URL('..', import.meta.url));

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    if (!/\.tsx?$/.test(name) || /\.(test|fixture)\.tsx?$/.test(name)) return [];
    return [path];
  });
}

describe('what is loaded on demand', () => {
  it('is imported statically by no part of the page', () => {
    const offenders: string[] = [];
    const STATIC = /^\s*import\s[^;]*?from\s+['"](yaml|[^'"]*\/(USER_GUIDE|RELEASE-NOTES)\.md\?raw)['"]/m;
    for (const path of sources(src)) {
      if (path.endsWith(join('lib', 'onDemand.ts'))) continue;
      const text = readText(path);
      if (STATIC.test(text.replace(/^\s*import\s+type\s[^;]*;/gm, ''))) offenders.push(path.slice(src.length));
    }
    expect(offenders).toEqual([]);
  });

  it('gives the two documents as their text and the YAML library whole', async () => {
    const [guide, notes, yaml] = await Promise.all([loadGuide(), loadReleaseNotes(), loadYaml()]);
    expect(guide.replace(/\r\n/g, '\n')).toBe(readText(new URL('../../docs/USER_GUIDE.md', import.meta.url)));
    expect(notes.replace(/\r\n/g, '\n')).toBe(readText(new URL('../../docs/RELEASE-NOTES.md', import.meta.url)));
    expect(yaml.parse('a: 1')).toEqual({ a: 1 });
  });

  it('loads each once', async () => {
    expect(loadGuide()).toBe(loadGuide());
    expect(loadYaml()).toBe(loadYaml());
    await loadGuide();
  });
});
