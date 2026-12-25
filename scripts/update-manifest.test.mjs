import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';

import { assetAddress, beforeFile, compareVersions, putAtAddress, withInstallers } from './update-manifest.mjs';

const REPO = 'Example-Org/example-installers';
const manifest = {
  version: '9.9.9',
  notes: 'What changed.',
  pub_date: '2026-01-01T00:00:00Z',
  platforms: {
    'windows-x86_64': { signature: 'FIXTURE-windows-signature', url: 'https://github.com/example/source/releases/download/v9.9.9/Example_9.9.9_x64-setup.exe' },
    'darwin-aarch64': { signature: 'FIXTURE-mac-signature', url: 'https://github.com/example/source/releases/download/v9.9.9/Example.app.tar.gz' },
    'darwin-x86_64': { signature: 'FIXTURE-mac-signature', url: 'https://github.com/example/source/releases/download/v9.9.9/Example.app.tar.gz' },
  },
};
const assets = [
  { name: 'Example_9.9.9_x64-setup.exe', id: 101 },
  { name: 'Example.app.tar.gz', id: 102 },
];

describe('the update file once the installers are where the update can fetch them', () => {
  it('names each installer by its asset, and changes nothing else', () => {
    const out = withInstallers(manifest, assets, REPO);
    expect(out.platforms['windows-x86_64'].url).toBe('https://api.github.com/repos/Example-Org/example-installers/releases/assets/101');
    expect(out.platforms['darwin-aarch64'].url).toBe('https://api.github.com/repos/Example-Org/example-installers/releases/assets/102');
    expect(out.platforms['darwin-x86_64'].url).toBe(out.platforms['darwin-aarch64'].url);
    for (const platform of Object.keys(manifest.platforms)) {
      expect(out.platforms[platform].signature).toBe(manifest.platforms[platform].signature);
    }
    expect({ version: out.version, notes: out.notes, pub_date: out.pub_date }).toEqual({ version: '9.9.9', notes: 'What changed.', pub_date: '2026-01-01T00:00:00Z' });
    // The file it was given is not written over.
    expect(manifest.platforms['windows-x86_64'].url).toContain('/releases/download/');
  });

  it('reads a file name written with escapes in its address', () => {
    const spaced = { ...manifest, platforms: { 'windows-x86_64': { signature: 's', url: 'https://github.com/example/source/releases/download/v9.9.9/Example%20App_x64-setup.exe' } } };
    expect(withInstallers(spaced, [{ name: 'Example App_x64-setup.exe', id: 7 }], REPO).platforms['windows-x86_64'].url).toMatch(/assets\/7$/);
  });

  it('refuses an installer that is not among the assets, or is there twice', () => {
    expect(() => withInstallers(manifest, [assets[0]], REPO)).toThrow(/darwin-aarch64: 0 assets named Example\.app\.tar\.gz/);
    expect(() => withInstallers(manifest, [...assets, { name: 'Example.app.tar.gz', id: 103 }], REPO)).toThrow(/2 assets named/);
  });

  it('refuses an installer with no signature, and a file that is not an update file', () => {
    const unsigned = { ...manifest, platforms: { 'windows-x86_64': { signature: '', url: manifest.platforms['windows-x86_64'].url } } };
    expect(() => withInstallers(unsigned, assets, REPO)).toThrow(/no signature/);
    expect(() => withInstallers({}, assets, REPO)).toThrow(/not an update file/);
  });

  it('writes only an address the application shows its pass to', () => {
    expect(assetAddress(REPO, 5)).toBe('https://api.github.com/repos/Example-Org/example-installers/releases/assets/5');
    for (const bad of ['no-slash', 'a/b/c', 'a/b?x', '../a/b']) expect(() => assetAddress(bad, 5), bad).toThrow(/not a repository/);
    for (const bad of [0, -1, 1.5, '5', null]) expect(() => assetAddress(REPO, bad), String(bad)).toThrow(/not an asset/);
  });
});

/** An update file's text, as it is published: one version, its installers. */
const fileFor = (version, asset = 1) => `${JSON.stringify(
  { version, notes: `What changed in ${version}.`, pub_date: '2026-01-01T00:00:00Z', platforms: { 'windows-x86_64': { signature: `FIXTURE-signature-${version}-${asset}`, url: `https://api.github.com/repos/${REPO}/releases/assets/${asset}` } } },
  null,
  2,
)}\n`;

describe('the file at the update address, and the one kept for each release of what was there before it', () => {
  const made = [];
  /** An empty folder, as the address's folder in a checkout. */
  const folder = () => {
    const dir = mkdtempSync(join(tmpdir(), 'update-address-'));
    made.push(dir);
    return dir;
  };
  const read = (dir, name) => (existsSync(join(dir, name)) ? readFileSync(join(dir, name), 'utf8') : null);
  /** Every file under the folder, by its path from it. */
  const files = (dir, under = '') =>
    readdirSync(join(dir, under), { withFileTypes: true })
      .flatMap((entry) => (entry.isDirectory() ? files(dir, `${under}${entry.name}/`) : [`${under}${entry.name}`]))
      .sort();
  afterEach(() => {
    for (const dir of made.splice(0)) rmSync(dir, { recursive: true, force: true });
  });

  it('orders release versions by their numbers, not as text', () => {
    expect(compareVersions('2.31.0', '2.32.0')).toBeLessThan(0);
    expect(compareVersions('2.9.0', '2.10.0')).toBeLessThan(0);
    expect(compareVersions('2.31.0', '2.31.0')).toBe(0);
    expect(compareVersions('2.31', '2.31.0')).toBe(0);
    expect(compareVersions('3.0.0', '2.99.99')).toBeGreaterThan(0);
    for (const bad of ['', 'v2.31.0', '2.31.0-beta', '2..1', null]) expect(() => compareVersions(bad, '1.0.0'), String(bad)).toThrow(/not a release version/);
  });

  it('names the file kept for a release as a copy of that release asks for it', () => {
    expect(beforeFile('9.2.0')).toBe('before/9.2.0.json');
    expect(beforeFile('9.10.3')).toBe('before/9.10.3.json');
    // A copy's version is always three numbers.
    expect(beforeFile('9.2')).toBe('before/9.2.0.json');
    for (const bad of ['', 'v9.2.0', '9.2.0-beta', '9.2.0.1', '../9.2.0', '9.2.0/x', null]) expect(() => beforeFile(bad), String(bad)).toThrow(/not a release version/);
  });

  it('puts the first file there and keeps nothing before it', () => {
    const dir = folder();
    expect(putAtAddress(dir, fileFor('9.1.0'))).toEqual({ version: '9.1.0', live: null, latest: true, before: null, left: null });
    expect(read(dir, 'latest.json')).toBe(fileFor('9.1.0'));
    expect(files(dir)).toEqual(['latest.json']);
  });

  it('keeps the file that was live as the newer release\'s own file of what came before it', () => {
    const dir = folder();
    putAtAddress(dir, fileFor('9.1.0', 11));
    expect(putAtAddress(dir, fileFor('9.2.0', 22))).toEqual({ version: '9.2.0', live: '9.1.0', latest: true, before: 'before/9.2.0.json', left: null });
    expect(read(dir, 'latest.json')).toBe(fileFor('9.2.0', 22));
    // Byte for byte the file every copy was told: its installers and signatures with it.
    expect(read(dir, 'before/9.2.0.json')).toBe(fileFor('9.1.0', 11));
    // The next release has a file of its own, and the earlier one's stays.
    expect(putAtAddress(dir, fileFor('9.3.0', 33)).before).toBe('before/9.3.0.json');
    expect(read(dir, 'latest.json')).toBe(fileFor('9.3.0', 33));
    expect(read(dir, 'before/9.3.0.json')).toBe(fileFor('9.2.0', 22));
    expect(read(dir, 'before/9.2.0.json')).toBe(fileFor('9.1.0', 11));
    // Nothing is left half-written beside them, and no file is shared by two releases.
    expect(files(dir)).toEqual(['before/9.2.0.json', 'before/9.3.0.json', 'latest.json']);
  });

  it('changes nothing on a second run for the same version', () => {
    const dir = folder();
    putAtAddress(dir, fileFor('9.1.0', 11));
    putAtAddress(dir, fileFor('9.2.0', 22));
    expect(putAtAddress(dir, fileFor('9.2.0', 22))).toEqual({ version: '9.2.0', live: '9.2.0', latest: false, before: null, left: null });
    expect(read(dir, 'before/9.2.0.json')).toBe(fileFor('9.1.0', 11));
    // A release cut again for the same version has new files: the file at
    // the address follows, and the version before it is still the one before.
    expect(putAtAddress(dir, fileFor('9.2.0', 23))).toEqual({ version: '9.2.0', live: '9.2.0', latest: true, before: null, left: null });
    expect(read(dir, 'latest.json')).toBe(fileFor('9.2.0', 23));
    expect(read(dir, 'before/9.2.0.json')).toBe(fileFor('9.1.0', 11));
    expect(files(dir)).toEqual(['before/9.2.0.json', 'latest.json']);
  });

  it('refuses an older version unless told, and then leaves every release\'s file alone', () => {
    const dir = folder();
    putAtAddress(dir, fileFor('9.1.0', 11));
    putAtAddress(dir, fileFor('9.2.0', 22));
    expect(() => putAtAddress(dir, fileFor('9.1.0', 11))).toThrow(/says 9\.2\.0, which is newer than 9\.1\.0: nothing is published \(say --older to put it back\)/);
    expect(read(dir, 'latest.json')).toBe(fileFor('9.2.0', 22));
    expect(putAtAddress(dir, fileFor('9.1.0', 11), { older: true })).toEqual({ version: '9.1.0', live: '9.2.0', latest: true, before: null, left: null });
    expect(read(dir, 'latest.json')).toBe(fileFor('9.1.0', 11));
    expect(read(dir, 'before/9.2.0.json')).toBe(fileFor('9.1.0', 11));
    // The release put back is not given a file that names a newer one.
    expect(files(dir)).toEqual(['before/9.2.0.json', 'latest.json']);
  });

  it('does not change what one release goes back to when others are published around it', () => {
    const dir = folder();
    putAtAddress(dir, fileFor('9.1.0', 11));
    putAtAddress(dir, fileFor('9.2.0', 22));
    putAtAddress(dir, fileFor('9.3.0', 33));
    // A patch of the earlier line is put at the address, and the newest again.
    putAtAddress(dir, fileFor('9.2.1', 44), { older: true });
    expect(putAtAddress(dir, fileFor('9.3.0', 33))).toEqual({ version: '9.3.0', live: '9.2.1', latest: true, before: null, left: '9.2.0' });
    // A copy of 9.3.0 is still told 9.2.0, the version it replaced, and one
    // of 9.2.0 is still told 9.1.0.
    expect(read(dir, 'before/9.3.0.json')).toBe(fileFor('9.2.0', 22));
    expect(read(dir, 'before/9.2.0.json')).toBe(fileFor('9.1.0', 11));
    // A release pulled and the next one cut after it: the next one's file
    // names what was live when it was published, and the pulled one's stays.
    putAtAddress(dir, fileFor('9.2.1', 44), { older: true });
    expect(putAtAddress(dir, fileFor('9.4.0', 55)).before).toBe('before/9.4.0.json');
    expect(read(dir, 'before/9.4.0.json')).toBe(fileFor('9.2.1', 44));
    expect(read(dir, 'before/9.3.0.json')).toBe(fileFor('9.2.0', 22));
    expect(files(dir)).toEqual(['before/9.2.0.json', 'before/9.3.0.json', 'before/9.4.0.json', 'latest.json']);
  });

  it('never publishes what is not an update file, and never keeps one for a release', () => {
    const dir = folder();
    for (const bad of ['', '{}', '{"version": 5}', '{"version": "next"}', '{"version": "9.1.0.1"}', 'not json']) {
      expect(() => putAtAddress(dir, bad), bad).toThrow(/not an update file|not a release version/);
    }
    expect(readdirSync(dir)).toEqual([]);
    // A live file that cannot be read as an update file is replaced, not kept.
    writeFileSync(join(dir, 'latest.json'), 'half a fi');
    expect(putAtAddress(dir, fileFor('9.1.0'))).toEqual({ version: '9.1.0', live: null, latest: true, before: null, left: null });
    expect(files(dir)).toEqual(['latest.json']);
  });

  it('does the same when run as the program the release script runs', () => {
    const dir = folder();
    const program = fileURLToPath(new URL('./update-manifest.mjs', import.meta.url));
    const run = (version, asset, ...flags) => {
      const published = join(dir, '..', `published-${process.pid}-${version}-${asset}.json`);
      writeFileSync(published, fileFor(version, asset));
      try {
        return execFileSync(process.execPath, [program, '--put', dir, published, ...flags], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
      } finally {
        rmSync(published, { force: true });
      }
    };
    expect(run('9.1.0', 11)).toBe('latest.json: now 9.1.0\n');
    expect(run('9.2.0', 22)).toBe('before/9.2.0.json: 9.1.0, the version before 9.2.0\nlatest.json: now 9.2.0\n');
    expect(run('9.2.0', 22)).toBe('');
    let refused = null;
    try {
      run('9.1.0', 11);
    } catch (e) {
      refused = e;
    }
    expect(refused?.status).toBe(1);
    expect(String(refused?.stderr)).toMatch(/nothing is published \(say --older to put it back\)/);
    expect(read(dir, 'latest.json')).toBe(fileFor('9.2.0', 22));
    expect(run('9.1.0', 11, '--older')).toBe('latest.json: now 9.1.0\n');
    expect(read(dir, 'before/9.2.0.json')).toBe(fileFor('9.1.0', 11));
    // Published again after it was put back: its own file is as it was.
    expect(run('9.2.0', 22)).toBe('latest.json: now 9.2.0\n');
    expect(run('9.0.5', 5, '--older')).toBe('latest.json: now 9.0.5\n');
    expect(run('9.2.0', 22)).toBe('before/9.2.0.json: left as it is (it says 9.1.0, and 9.0.5 was live)\nlatest.json: now 9.2.0\n');
    expect(read(dir, 'before/9.2.0.json')).toBe(fileFor('9.1.0', 11));
  });
});
