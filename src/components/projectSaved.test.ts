/**
 * A save is not a new project.
 *
 * The open project's details are a new object after every save, the
 * autosave two and a half seconds after each edit among them. A panel whose
 * effect was keyed on that object did its work again at every save: Compare
 * forgot the two runs chosen and the comparison on screen, and the panels
 * beside it read their lists, and one a whole crawl result, from the
 * backend again. What such an effect means is "another project", which is
 * the project's id. This fails on the next one keyed on the whole object.
 */
import { readdirSync, statSync } from 'fs';
import { join } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

import { readText } from '../lib/sourceText.fixture';

const root = fileURLToPath(new URL('.', import.meta.url));

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return files(path);
    return /\.tsx$/.test(name) && !/\.test\.tsx$/.test(name) ? [path] : [];
  });
}

/** The one place the whole object is meant: a save coming back is what
 *  arms the next autosave. */
const MEANT = new Set(['TopBar.tsx: [meta, dirty]']);

/** Every dependency list in a source that names `meta` whole. */
function keyedOnWholeProject(source: string): string[] {
  const plain = source.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
  const found: string[] = [];
  // The last argument of a hook: `}, [a, b])` or, on lines of its own, `[a, b],\n)`.
  for (const m of plain.matchAll(/,\s*\[([^[\]]*)\]\s*,?\s*\)/g)) {
    const deps = (m[1] ?? '').split(',').map((d) => d.trim()).filter(Boolean);
    if (deps.includes('meta')) found.push(`[${deps.join(', ')}]`);
  }
  return found;
}

describe('effects that belong to the open project', () => {
  it('finds a dependency list naming the whole object, however it is laid out', () => {
    expect(keyedOnWholeProject('useEffect(() => { load(); }, [kind, meta, timeFormat]);')).toEqual(['[kind, meta, timeFormat]']);
    expect(keyedOnWholeProject('const x = useMemo(\n  () => f(meta),\n  [failed, meta],\n);')).toEqual(['[failed, meta]']);
    expect(keyedOnWholeProject('useEffect(() => { load(); }, [projectId, meta?.site, meta.name]);')).toEqual([]);
    expect(keyedOnWholeProject('// }, [meta]);\nuseEffect(() => {}, [metadata]);')).toEqual([]);
  });

  it('are keyed on its id, never on the object a save replaces', () => {
    const offenders = files(root)
      .flatMap((path) => keyedOnWholeProject(readText(path)).map((deps) => `${path.slice(root.length)}: ${deps}`))
      .filter((o) => !MEANT.has(o));
    expect(offenders, 'select the id (useStore((s) => s.meta?.id)) and depend on that; read the rest through useStore.getState() when it is wanted').toEqual([]);
  });
});
