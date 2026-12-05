/**
 * Laying libvisio's converter for the Windows installer: only the pinned
 * archives are read, only the files the manifest names are taken out of
 * them, and each is written under its own name in one flat folder.
 */
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import zlib from 'node:zlib';
import { afterEach, describe, expect, it } from 'vitest';

import { lay, readManifest, sha256, untar } from './windows-libvisio.mjs';

/** A tar entry: a ustar header, then the body padded to 512. */
function entry(name, body, type = '0') {
  const header = Buffer.alloc(512);
  header.write(name.slice(0, 100), 0);
  header.write('0000644\0', 100);
  header.write(`${body.length.toString(8).padStart(11, '0')}\0`, 124);
  header.write(type, 156);
  header.write('ustar\0', 257);
  header.write('        ', 148);
  let sum = 0;
  for (const b of header) sum += b;
  header.write(`${sum.toString(8).padStart(6, '0')}\0 `, 148);
  const padded = Buffer.alloc(Math.ceil(body.length / 512) * 512);
  Buffer.from(body).copy(padded);
  return Buffer.concat([header, padded]);
}
const tar = (...entries) => Buffer.concat([...entries, Buffer.alloc(1024)]);
const pax = (path) => {
  const line = ` path=${path}\n`;
  const len = String(line.length + String(line.length).length);
  return entry('PaxHeader', `${len}${line}`, 'x');
};

const dirs = [];
const temp = () => {
  const d = mkdtempSync(join(tmpdir(), 'visio-lay-'));
  dirs.push(d);
  return d;
};
afterEach(() => {
  while (dirs.length) rmSync(dirs.pop(), { recursive: true, force: true });
});

describe('laying the Windows Visio converter', () => {
  it('reads the files asked for, long names included, and nothing else', () => {
    const long = `ucrt64/${'deep/'.repeat(30)}tool.exe`;
    const files = untar(
      tar(entry('ucrt64/bin/a.dll', 'A'), entry('ucrt64/bin/b.dll', 'B'), pax(long), entry('short-name', 'T')),
      new Set(['ucrt64/bin/a.dll', long]),
    );
    expect([...files.keys()].sort()).toEqual([long, 'ucrt64/bin/a.dll'].sort());
    expect(files.get(long).toString()).toBe('T');
  });

  it('pins every package and takes only programs and libraries', () => {
    const manifest = readManifest();
    expect(manifest.repository).toBe('https://repo.msys2.org/mingw/ucrt64/');
    const taken = manifest.packages.flatMap((p) => p.take.map((t) => t.split('/').pop()));
    expect(taken).toEqual(expect.arrayContaining(['vss2xhtml.exe', 'vsd2xhtml.exe', 'libvisio-0.1.dll']));
    expect(new Set(taken).size).toBe(taken.length);
    for (const p of manifest.packages) {
      expect(p.sha256).toMatch(/^[0-9a-f]{64}$/);
      expect(p.source).toMatch(/^https:\/\/repo\.msys2\.org\/mingw\/sources\//);
      for (const f of p.licenceFiles) expect(existsSync(join('scripts/visio/licenses', f)), f).toBe(true);
    }
  });

  it.runIf(typeof zlib.zstdCompressSync === 'function')('lays a pinned archive flat and refuses one that is not the pinned one', async () => {
    const archive = zlib.zstdCompressSync(
      tar(entry('ucrt64/bin/tool.exe', 'MZtool'), entry('ucrt64/bin/lib.dll', 'MZlib'), entry('ucrt64/bin/other.exe', 'MZother')),
    );
    const pkg = { name: 'tool', version: '1-1', file: 'tool-1-1-any.pkg.tar.zst', sha256: sha256(archive), take: ['ucrt64/bin/tool.exe', 'ucrt64/bin/lib.dll'] };
    const out = join(temp(), 'visio');
    const cache = temp();
    const fetched = [];
    const fetchBytes = async (url) => {
      fetched.push(url);
      return archive;
    };
    const manifest = { repository: 'https://example.invalid/repo/', packages: [pkg] };
    const { files } = await lay({ out, cache, manifest, fetchBytes, log: () => {} });
    expect(fetched).toEqual(['https://example.invalid/repo/tool-1-1-any.pkg.tar.zst']);
    expect(files).toEqual(['tool.exe', 'lib.dll']);
    expect(readdirSync(out).sort()).toEqual(['lib.dll', 'tool.exe']);
    expect(readFileSync(join(out, 'tool.exe'), 'utf8')).toBe('MZtool');
    // From the cache the second time: nothing fetched.
    await lay({ out, cache, manifest, fetchBytes, log: () => {} });
    expect(fetched).toHaveLength(1);

    const tampered = { ...manifest, packages: [{ ...pkg, file: 'other-1-1-any.pkg.tar.zst', sha256: '0'.repeat(64) }] };
    await expect(lay({ out, cache, manifest: tampered, fetchBytes, log: () => {} })).rejects.toThrow(/is not the pinned/);
    const missing = { ...manifest, packages: [{ ...pkg, take: ['ucrt64/bin/absent.dll'] }] };
    await expect(lay({ out, cache, manifest: missing, fetchBytes, log: () => {} })).rejects.toThrow(/holds no ucrt64\/bin\/absent\.dll/);
  });
});
