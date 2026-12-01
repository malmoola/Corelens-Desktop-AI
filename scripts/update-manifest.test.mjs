import { describe, expect, it } from 'vitest';

import { assetAddress, withInstallers } from './update-manifest.mjs';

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
