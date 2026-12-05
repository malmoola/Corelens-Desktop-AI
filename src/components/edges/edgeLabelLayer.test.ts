/**
 * React Flow's `EdgeLabelRenderer` subscribes to React Flow's store and
 * looks the label layer up in the DOM on every change to it. One per link
 * was two thousand lookups for each frame of a drag on a large page, so the
 * links share the one the label layer mounts (edgeHitLayer.tsx) and draw
 * into its hosts. A link reaches for one of its own only when no layer is
 * mounted. This fails on the next component that mounts one per link.
 */
import { readdirSync, statSync } from 'fs';
import { join, relative } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import { readText } from '../../lib/sourceText.fixture';

const root = fileURLToPath(new URL('../..', import.meta.url));

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return files(path);
    return /\.tsx$/.test(name) && !/\.test\.tsx$/.test(name) ? [path] : [];
  });
}

/** Each place an `<EdgeLabelRenderer>` is opened, as `file: enclosing function`. */
function renderers(): string[] {
  const out: string[] = [];
  for (const path of files(root)) {
    const text = readText(path);
    const lines = text.split('\n');
    lines.forEach((line, i) => {
      if (!/<EdgeLabelRenderer[\s>]/.test(line)) return;
      let fn = '(top level)';
      for (let j = i; j >= 0; j--) {
        const m = /^(?:export )?function (\w+)/.exec(lines[j] ?? '');
        if (m) { fn = m[1] ?? fn; break; }
      }
      out.push(`${relative(root, path).replace(/\\/g, '/')}: ${fn}`);
    });
  }
  return out.sort();
}

describe('the label layer', () => {
  it('is reached through one shared renderer, and a link has one of its own only without it', () => {
    expect(renderers()).toEqual([
      'components/edges/LiveEdge.tsx: InLabelLayer',
      'components/edges/edgeHitLayer.tsx: EdgeHitLayer',
    ]);
  });

  it('draws a link into the shared hosts whenever they are mounted', () => {
    const src = readText(join(root, 'components/edges/LiveEdge.tsx'));
    const body = src.slice(src.indexOf('function InLabelLayer('), src.indexOf('function LiveEdgeInner('));
    expect(body).toMatch(/if \(hosts\) \{[\s\S]*createPortal\(band, hosts\.hit\)[\s\S]*createPortal\(children, hosts\.labels\)/);
    expect(body.indexOf('createPortal(children, hosts.labels)')).toBeLessThan(body.indexOf('<EdgeLabelRenderer>'));
  });
});
