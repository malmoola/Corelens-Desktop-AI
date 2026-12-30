import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';

import * as program from './update-manifest.mjs';
import { PUBLIC_REPO, compareVersions, publicAddress, putAtAddress, withInstallers } from './update-manifest.mjs';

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
  it('names each installer at its public address, and changes nothing else', () => {
    const out = withInstallers(manifest, assets, REPO);
    expect(out.platforms['windows-x86_64'].url).toBe('https://github.com/Example-Org/example-installers/releases/download/v9.9.9/Example_9.9.9_x64-setup.exe');
    expect(out.platforms['darwin-aarch64'].url).toBe('https://github.com/Example-Org/example-installers/releases/download/v9.9.9/Example.app.tar.gz');
    // Nothing a copy would need a credential for: not the interface's
    // address, and no repository but the public one.
    expect(JSON.stringify(out)).not.toMatch(/api\.github\.com|releases\/assets\//);
    for (const entry of Object.values(withInstallers(manifest, assets).platforms)) {
      expect(entry.url.startsWith(`https://github.com/${PUBLIC_REPO}/releases/download/v9.9.9/`), entry.url).toBe(true);
    }
    expect(withInstallers(manifest, assets).platforms['windows-x86_64'].url).toBe(`https://github.com/${PUBLIC_REPO}/releases/download/v9.9.9/Example_9.9.9_x64-setup.exe`);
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
    expect(withInstallers(spaced, [{ name: 'Example App_x64-setup.exe', id: 7 }], REPO).platforms['windows-x86_64'].url).toMatch(/\/releases\/download\/v9\.9\.9\/Example%20App_x64-setup\.exe$/);
  });

  it('refuses an installer that is not among the assets, or is there twice', () => {
    expect(() => withInstallers(manifest, [assets[0]], REPO)).toThrow(/darwin-aarch64: 0 assets named Example\.app\.tar\.gz/);
    expect(() => withInstallers(manifest, [...assets, { name: 'Example.app.tar.gz', id: 103 }], REPO)).toThrow(/2 assets named/);
  });

  it('lists only the platforms the release has, and refuses one that has none', () => {
    const { 'windows-x86_64': _windows, ...mac } = manifest.platforms;
    const macOnly = { ...manifest, platforms: mac };
    // The Mac archive alone is among the assets: that is enough.
    const out = withInstallers(macOnly, [assets[1]], REPO);
    expect(Object.keys(out.platforms).sort()).toEqual(['darwin-aarch64', 'darwin-x86_64']);
    expect(JSON.stringify(out)).not.toMatch(/windows|setup\.exe/);
    // An installer lying among the assets is not put into the file.
    expect(Object.keys(withInstallers(macOnly, assets, REPO).platforms).sort()).toEqual(['darwin-aarch64', 'darwin-x86_64']);
    expect(() => withInstallers({ ...manifest, platforms: {} }, assets, REPO)).toThrow(/names no platform/);
  });

  it('refuses an installer with no signature, and a file that is not an update file', () => {
    const unsigned = { ...manifest, platforms: { 'windows-x86_64': { signature: '', url: manifest.platforms['windows-x86_64'].url } } };
    expect(() => withInstallers(unsigned, assets, REPO)).toThrow(/no signature/);
    expect(() => withInstallers({}, assets, REPO)).toThrow(/not an update file/);
  });

  it('writes only the public address of a file of a release', () => {
    expect(PUBLIC_REPO).toBe('Ritaj-LLC/corelens-desktop-ai-public');
    expect(publicAddress('9.9.9', 'Example_9.9.9_x64-setup.exe', REPO)).toBe('https://github.com/Example-Org/example-installers/releases/download/v9.9.9/Example_9.9.9_x64-setup.exe');
    for (const bad of ['no-slash', 'a/b/c', 'a/b?x', '../a/b']) expect(() => publicAddress('9.9.9', 'x.exe', bad), bad).toThrow(/not a repository/);
    for (const bad of ['', 'v9.9.9', '9.9.9-beta', '../9', null]) expect(() => publicAddress(bad, 'x.exe', REPO), String(bad)).toThrow(/not a release version/);
    for (const bad of ['', '../x.exe', 'a/b.exe', 'x.exe?to=elsewhere', '.hidden', null, 5]) expect(() => publicAddress('9.9.9', bad, REPO), String(bad)).toThrow(/not a file name/);
  });
});

/** An update file's text, as it is published: one version, its installers. */
const fileFor = (version, asset = 1) => `${JSON.stringify(
  { version, notes: `What changed in ${version}.`, pub_date: '2026-01-01T00:00:00Z', platforms: { 'windows-x86_64': { signature: `FIXTURE-signature-${version}-${asset}`, url: `https://github.com/${REPO}/releases/download/v${version}/Example_${asset}.exe` } } },
  null,
  2,
)}\n`;

describe('the file at the update address', () => {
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

  it('puts the first file there, and that file alone', () => {
    const dir = folder();
    expect(putAtAddress(dir, fileFor('9.1.0'))).toEqual({ version: '9.1.0', live: null, latest: true });
    expect(read(dir, 'latest.json')).toBe(fileFor('9.1.0'));
    expect(files(dir)).toEqual(['latest.json']);
  });

  it('replaces the live file with a newer release, and writes no file beside it', () => {
    const dir = folder();
    putAtAddress(dir, fileFor('9.1.0', 11));
    expect(putAtAddress(dir, fileFor('9.2.0', 22))).toEqual({ version: '9.2.0', live: '9.1.0', latest: true });
    expect(read(dir, 'latest.json')).toBe(fileFor('9.2.0', 22));
    expect(putAtAddress(dir, fileFor('9.3.0', 33))).toEqual({ version: '9.3.0', live: '9.2.0', latest: true });
    expect(read(dir, 'latest.json')).toBe(fileFor('9.3.0', 33));
    // The file that was live is kept nowhere, and nothing is left half-written.
    expect(files(dir)).toEqual(['latest.json']);
  });

  it('changes nothing on a second run for the same version', () => {
    const dir = folder();
    putAtAddress(dir, fileFor('9.1.0', 11));
    putAtAddress(dir, fileFor('9.2.0', 22));
    expect(putAtAddress(dir, fileFor('9.2.0', 22))).toEqual({ version: '9.2.0', live: '9.2.0', latest: false });
    // A release cut again for the same version has new files: the file at
    // the address follows.
    expect(putAtAddress(dir, fileFor('9.2.0', 23))).toEqual({ version: '9.2.0', live: '9.2.0', latest: true });
    expect(read(dir, 'latest.json')).toBe(fileFor('9.2.0', 23));
    expect(files(dir)).toEqual(['latest.json']);
  });

  it('refuses an older version unless told', () => {
    const dir = folder();
    putAtAddress(dir, fileFor('9.1.0', 11));
    putAtAddress(dir, fileFor('9.2.0', 22));
    expect(() => putAtAddress(dir, fileFor('9.1.0', 11))).toThrow(/says 9\.2\.0, which is newer than 9\.1\.0: nothing is published \(say --older to put it back\)/);
    expect(read(dir, 'latest.json')).toBe(fileFor('9.2.0', 22));
    expect(putAtAddress(dir, fileFor('9.1.0', 11), { older: true })).toEqual({ version: '9.1.0', live: '9.2.0', latest: true });
    expect(read(dir, 'latest.json')).toBe(fileFor('9.1.0', 11));
    expect(files(dir)).toEqual(['latest.json']);
  });

  it('leaves what an earlier release kept in the folder as it is, and adds nothing to it', () => {
    const dir = folder();
    putAtAddress(dir, fileFor('9.1.0', 11));
    // Files of earlier releases, written when each was published.
    mkdirSync(join(dir, 'before'));
    writeFileSync(join(dir, 'before/9.1.0.json'), fileFor('9.0.0', 1));
    writeFileSync(join(dir, 'before/9.0.0.json'), 'as it was written');
    putAtAddress(dir, fileFor('9.2.0', 22));
    putAtAddress(dir, fileFor('9.1.5', 15), { older: true });
    putAtAddress(dir, fileFor('9.3.0', 33));
    expect(read(dir, 'before/9.1.0.json')).toBe(fileFor('9.0.0', 1));
    expect(read(dir, 'before/9.0.0.json')).toBe('as it was written');
    expect(files(dir)).toEqual(['before/9.0.0.json', 'before/9.1.0.json', 'latest.json']);
  });

  it('never publishes what is not an update file', () => {
    const dir = folder();
    for (const bad of ['', '{}', '{"version": 5}', '{"version": "next"}', '{"version": "9.1.0.1"}', 'not json']) {
      expect(() => putAtAddress(dir, bad), bad).toThrow(/not an update file|not a release version/);
    }
    expect(readdirSync(dir)).toEqual([]);
    // A live file that cannot be read as an update file is replaced.
    writeFileSync(join(dir, 'latest.json'), 'half a fi');
    expect(putAtAddress(dir, fileFor('9.1.0'))).toEqual({ version: '9.1.0', live: null, latest: true });
    expect(files(dir)).toEqual(['latest.json']);
  });

  it('knows one place for the installers, and keeps no file of the release before', () => {
    expect(Object.keys(program).sort()).toEqual(['LATEST', 'PUBLIC_REPO', 'compareVersions', 'publicAddress', 'putAtAddress', 'withInstallers']);
    const source = readFileSync(fileURLToPath(new URL('./update-manifest.mjs', import.meta.url)), 'utf8');
    expect(source.match(/[A-Za-z0-9_.-]+\/corelens-[a-z-]+/g)).toEqual([PUBLIC_REPO]);
    expect(source).not.toMatch(/--to-keep|before\//);
  });

  it('says the public repository and writes a release\'s update file when run as a program', () => {
    const dir = folder();
    const path = fileURLToPath(new URL('./update-manifest.mjs', import.meta.url));
    const run = (...args) => execFileSync(process.execPath, [path, ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
    expect(run('--public-repository')).toBe(`${PUBLIC_REPO}\n`);
    const latest = join(dir, '..', `latest-${process.pid}-program.json`);
    const listed = join(dir, '..', `assets-${process.pid}-program.json`);
    made.push(latest, listed);
    // The update file of a release, written with no repository named: the public one.
    writeFileSync(latest, JSON.stringify(manifest));
    writeFileSync(listed, JSON.stringify(assets));
    const out = JSON.parse(run(latest, listed));
    expect(out.platforms['windows-x86_64'].url).toBe(`https://github.com/${PUBLIC_REPO}/releases/download/v9.9.9/Example_9.9.9_x64-setup.exe`);
    expect(out.platforms['windows-x86_64'].signature).toBe('FIXTURE-windows-signature');
    // An installer that is not in the public release: nothing is printed.
    writeFileSync(listed, JSON.stringify([assets[0]]));
    let refused = null;
    try {
      run(latest, listed);
    } catch (e) {
      refused = e;
    }
    expect(refused?.status).toBe(1);
    expect(String(refused?.stdout)).toBe('');
    expect(String(refused?.stderr)).toMatch(/0 assets named Example\.app\.tar\.gz/);
    // What used to list an earlier release's files is no longer a use of it.
    refused = null;
    try {
      run('--to-keep', dir, latest);
    } catch (e) {
      refused = e;
    }
    expect(refused?.status).toBe(1);
    expect(String(refused?.stdout)).toBe('');
  });

  it('does the same when run as the program the release script runs', () => {
    const dir = folder();
    const path = fileURLToPath(new URL('./update-manifest.mjs', import.meta.url));
    const run = (version, asset, ...flags) => {
      const published = join(dir, '..', `published-${process.pid}-${version}-${asset}.json`);
      writeFileSync(published, fileFor(version, asset));
      try {
        return execFileSync(process.execPath, [path, '--put', dir, published, ...flags], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
      } finally {
        rmSync(published, { force: true });
      }
    };
    expect(run('9.1.0', 11)).toBe('latest.json: now 9.1.0\n');
    expect(run('9.2.0', 22)).toBe('latest.json: now 9.2.0\n');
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
    expect(run('9.2.0', 22)).toBe('latest.json: now 9.2.0\n');
    expect(files(dir)).toEqual(['latest.json']);
  });
});
