import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';

import { FORMER_REPO, PUBLIC_REPO, beforeFile, compareVersions, formerFiles, installerFile, madePublic, publicAddress, putAtAddress, toKeep, withInstallers } from './update-manifest.mjs';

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
    // address, and not the repository that is not open to the public.
    expect(JSON.stringify(out)).not.toMatch(/api\.github\.com|releases\/assets\//);
    expect(JSON.stringify(withInstallers(manifest, assets))).not.toContain(FORMER_REPO);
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

  it('knows the file each platform installs', () => {
    expect(installerFile('windows-x86_64', '9.1.0')).toBe('Corelens-Desktop-AI_9.1.0_x64-setup.exe');
    expect(installerFile('darwin-aarch64', '9.1.0')).toBe('Corelens-Desktop-AI.app.tar.gz');
    expect(installerFile('darwin-x86_64', '9.1.0')).toBe('Corelens-Desktop-AI.app.tar.gz');
    expect(() => installerFile('linux-x86_64', '9.1.0')).toThrow(/no installer is known for linux-x86_64/);
    expect(() => installerFile('windows-x86_64', 'next')).toThrow(/not a release version/);
  });
});

/** An update file's text as an earlier release wrote it: each installer an
 *  asset of the repository that is not open to the public. */
const formerAsset = (id) => `https://api.github.com/repos/${FORMER_REPO}/releases/assets/${id}`;
const formerFile = (version, extra = {}) => `${JSON.stringify(
  {
    version,
    notes: `What changed in ${version}.`,
    pub_date: '2026-01-01T00:00:00Z',
    platforms: {
      'windows-x86_64': { signature: `FIXTURE-windows-signature-${version}`, url: formerAsset(11) },
      'darwin-aarch64': { signature: `FIXTURE-mac-signature-${version}`, url: formerAsset(12) },
      'darwin-x86_64': { signature: `FIXTURE-mac-signature-${version}`, url: formerAsset(12) },
      ...extra,
    },
  },
  null,
  2,
)}\n`;

describe('an update file of an earlier release, kept for going back', () => {
  it('names each installer at the public address of that version\'s file, signatures untouched', () => {
    const was = JSON.parse(formerFile('9.1.0'));
    const now = JSON.parse(madePublic(formerFile('9.1.0')));
    const base = `https://github.com/${PUBLIC_REPO}/releases/download/v9.1.0`;
    expect(now.platforms['windows-x86_64'].url).toBe(`${base}/Corelens-Desktop-AI_9.1.0_x64-setup.exe`);
    expect(now.platforms['darwin-aarch64'].url).toBe(`${base}/Corelens-Desktop-AI.app.tar.gz`);
    expect(now.platforms['darwin-x86_64'].url).toBe(`${base}/Corelens-Desktop-AI.app.tar.gz`);
    for (const platform of Object.keys(was.platforms)) {
      expect(now.platforms[platform].signature).toBe(was.platforms[platform].signature);
      expect(Object.keys(now.platforms[platform])).toEqual(Object.keys(was.platforms[platform]));
    }
    expect({ ...now, platforms: null }).toEqual({ ...was, platforms: null });
    expect(madePublic(formerFile('9.1.0'))).not.toContain(FORMER_REPO);
    expect(madePublic(formerFile('9.1.0'))).not.toContain('api.github.com');
  });

  it('gives back byte for byte a file that names nothing there', () => {
    const publicFile = `{"version":"9.1.0","platforms":{"windows-x86_64":{"signature":"FIXTURE","url":"${publicAddress('9.1.0', 'Corelens-Desktop-AI_9.1.0_x64-setup.exe')}"}}}`;
    expect(madePublic(publicFile)).toBe(publicFile);
    expect(formerFiles(publicFile)).toBeNull();
    for (const text of ['', 'half a fi', '{"version": "9.1.0"}']) {
      expect(madePublic(text)).toBe(text);
      expect(formerFiles(text)).toBeNull();
    }
    // Only an asset of that repository is rewritten: another repository's,
    // another host's, or something that is not an asset stays as written.
    const elsewhere = ['https://api.github.com/repos/someone/else/releases/assets/5', `https://example.test/repos/${FORMER_REPO}/releases/assets/5`, `https://api.github.com/repos/${FORMER_REPO}/releases/assets/latest`, `https://api.github.com/repos/${FORMER_REPO}/releases/assets/5/extra`];
    for (const url of elsewhere) {
      const text = JSON.stringify({ version: '9.1.0', platforms: { 'windows-x86_64': { signature: 'FIXTURE', url } } });
      expect(madePublic(text), url).toBe(text);
    }
  });

  it('leaves an address that is already elsewhere beside one that is rewritten', () => {
    const mixed = formerFile('9.1.0', { 'darwin-x86_64': { signature: 'FIXTURE-other', url: 'https://example.test/other.tar.gz' } });
    const now = JSON.parse(madePublic(mixed));
    expect(now.platforms['darwin-x86_64']).toEqual({ signature: 'FIXTURE-other', url: 'https://example.test/other.tar.gz' });
    expect(now.platforms['darwin-aarch64'].url).toContain('/releases/download/v9.1.0/');
  });

  it('lists the files that have to be at their public address, each once', () => {
    expect(formerFiles(formerFile('9.1.0'))).toEqual({ version: '9.1.0', files: ['Corelens-Desktop-AI_9.1.0_x64-setup.exe', 'Corelens-Desktop-AI.app.tar.gz'] });
  });

  it('refuses a platform whose file it does not know, and writes nothing for it', () => {
    const unknown = formerFile('9.1.0', { 'linux-x86_64': { signature: 'FIXTURE', url: formerAsset(13) } });
    expect(() => madePublic(unknown)).toThrow(/no installer is known for linux-x86_64/);
  });
});

/** An update file's text, as it is published: one version, its installers. */
const fileFor = (version, asset = 1) => `${JSON.stringify(
  { version, notes: `What changed in ${version}.`, pub_date: '2026-01-01T00:00:00Z', platforms: { 'windows-x86_64': { signature: `FIXTURE-signature-${version}-${asset}`, url: `https://github.com/${REPO}/releases/download/v${version}/Example_${asset}.exe` } } },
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

  it('keeps a file that named the former repository with its installers at their public address', () => {
    const dir = folder();
    putAtAddress(dir, formerFile('9.1.0'));
    const next = fileFor('9.2.0', 22);
    // Said before anything is written: the files that have to be public first.
    expect(toKeep(dir, next)).toEqual({ version: '9.1.0', files: ['Corelens-Desktop-AI_9.1.0_x64-setup.exe', 'Corelens-Desktop-AI.app.tar.gz'] });
    expect(files(dir)).toEqual(['latest.json']);
    expect(putAtAddress(dir, next)).toEqual({ version: '9.2.0', live: '9.1.0', latest: true, before: 'before/9.2.0.json', left: null });
    expect(read(dir, 'before/9.2.0.json')).toBe(madePublic(formerFile('9.1.0')));
    expect(read(dir, 'before/9.2.0.json')).not.toContain(FORMER_REPO);
    expect(JSON.parse(read(dir, 'before/9.2.0.json')).platforms['windows-x86_64']).toEqual({
      signature: 'FIXTURE-windows-signature-9.1.0',
      url: `https://github.com/${PUBLIC_REPO}/releases/download/v9.1.0/Corelens-Desktop-AI_9.1.0_x64-setup.exe`,
    });
    // A second run keeps nothing more, asks for nothing, and does not take
    // the file it wrote for one that differs from what was live.
    expect(toKeep(dir, next)).toBeNull();
    expect(putAtAddress(dir, next)).toEqual({ version: '9.2.0', live: '9.2.0', latest: false, before: null, left: null });
  });

  it('leaves alone a file kept before, whatever address it names', () => {
    const dir = folder();
    putAtAddress(dir, formerFile('9.1.0'));
    // Kept by an earlier release, as that release wrote it.
    const keptThen = formerFile('9.0.0');
    mkdirSync(join(dir, 'before'));
    writeFileSync(join(dir, 'before/9.1.0.json'), keptThen);
    putAtAddress(dir, fileFor('9.2.0', 22));
    expect(read(dir, 'before/9.1.0.json')).toBe(keptThen);
    expect(read(dir, 'before/9.2.0.json')).toBe(madePublic(formerFile('9.1.0')));
    // Run again with the file for 9.2.0 already kept: it is not written again.
    putAtAddress(dir, formerFile('9.1.5'), { older: true });
    expect(toKeep(dir, fileFor('9.2.0', 22))).toBeNull();
    expect(putAtAddress(dir, fileFor('9.2.0', 22)).left).toBe('9.1.0');
    expect(read(dir, 'before/9.2.0.json')).toBe(madePublic(formerFile('9.1.0')));
  });

  it('asks for no file to be made public when none would be kept or none is named that way', () => {
    const dir = folder();
    // Nothing live yet.
    expect(toKeep(dir, fileFor('9.1.0'))).toBeNull();
    putAtAddress(dir, formerFile('9.2.0'));
    // The same version again, and an older one put back: nothing is kept.
    expect(toKeep(dir, formerFile('9.2.0'))).toBeNull();
    expect(toKeep(dir, fileFor('9.1.0'))).toBeNull();
    // A live file whose installers are public already.
    putAtAddress(dir, fileFor('9.3.0', 33));
    expect(toKeep(dir, fileFor('9.4.0', 44))).toBeNull();
    expect(() => toKeep(dir, 'not json')).toThrow(/not an update file/);
  });

  it('says the public repository and the files to make public when run as a program', () => {
    const dir = folder();
    const program = fileURLToPath(new URL('./update-manifest.mjs', import.meta.url));
    const run = (...args) => execFileSync(process.execPath, [program, ...args], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
    expect(run('--public-repository')).toBe(`${PUBLIC_REPO}\n`);
    putAtAddress(dir, formerFile('9.1.0'));
    const published = join(dir, '..', `published-${process.pid}-to-keep.json`);
    const latest = join(dir, '..', `latest-${process.pid}-to-keep.json`);
    const listed = join(dir, '..', `assets-${process.pid}-to-keep.json`);
    made.push(published, latest, listed);
    writeFileSync(published, fileFor('9.2.0', 22));
    expect(run('--to-keep', dir, published)).toBe('9.1.0\tCorelens-Desktop-AI_9.1.0_x64-setup.exe\n9.1.0\tCorelens-Desktop-AI.app.tar.gz\n');
    expect(files(dir)).toEqual(['latest.json']);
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
