/**
 * The offline Windows installer is the standard build with one more config
 * merged over it. Tauri merges `--config` files as JSON merge patches
 * (objects merge key by key, arrays and scalars are replaced), in the order
 * given. This checks that the merge the local build script asks for keeps the
 * sidecar and switches the WebView2 mode, and that the script and the CI job
 * stay as intended.
 */
import { readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

const text = (name) => readFileSync(new URL(`../${name}`, import.meta.url), 'utf8');
const json = (name) => JSON.parse(text(name));

function mergePatch(target, patch) {
  if (patch === null || typeof patch !== 'object' || Array.isArray(patch)) return patch;
  const out = target && typeof target === 'object' && !Array.isArray(target) ? { ...target } : {};
  for (const [k, v] of Object.entries(patch)) {
    if (v === null) delete out[k];
    else out[k] = mergePatch(out[k], v);
  }
  return out;
}

const merged = (...files) => files.reduce((acc, f) => mergePatch(acc, json(`src-tauri/${f}`)), {});

describe('the offline installer config', () => {
  const standard = merged('tauri.conf.json', 'tauri.sidecar.conf.json');
  const offline = merged('tauri.conf.json', 'tauri.sidecar.conf.json', 'tauri.offline.conf.json');

  it('keeps the online bootstrapper in the standard build', () => {
    expect(standard.bundle.windows.webviewInstallMode.type).toBe('downloadBootstrapper');
  });

  it('bundles WebView2 inside the installer', () => {
    expect(offline.bundle.windows.webviewInstallMode.type).toBe('offlineInstaller');
  });

  it('keeps the sidecar and every other resource', () => {
    expect(offline.bundle.resources['sidecar/']).toBe('sidecar/');
    expect(offline.bundle.resources).toEqual(standard.bundle.resources);
    expect(offline.bundle.externalBin ?? null).toEqual(standard.bundle.externalBin ?? null);
  });

  it('differs from the standard build only in WebView2 mode and targets', () => {
    const strip = (c) => {
      const { webviewInstallMode, ...windows } = c.bundle.windows;
      return { ...c, bundle: { ...c.bundle, targets: null, windows } };
    };
    expect(strip(offline)).toEqual(strip(standard));
    expect(offline.bundle.targets).toEqual(['nsis', 'msi']);
  });

  it('is what build-windows-local.ps1 -Offline merges, sidecar first', () => {
    const ps = text('scripts/build-windows-local.ps1');
    expect(ps).toMatch(/\[switch\]\$Offline/);
    const sidecar = ps.indexOf('tauri.sidecar.conf.json');
    const off = ps.indexOf('tauri.offline.conf.json');
    expect(sidecar).toBeGreaterThan(-1);
    expect(off).toBeGreaterThan(sidecar);
    expect(ps).toContain('--bundles nsis @configs @extra');
  });

  it('ships the Visio converter in the standard and the offline installer alike', () => {
    const withVisio = merged('tauri.conf.json', 'tauri.sidecar.conf.json', 'tauri.visio.conf.json', 'tauri.offline.conf.json');
    expect(withVisio.bundle.resources['visio/']).toBe('visio/');
    expect(withVisio.bundle.resources['sidecar/']).toBe('sidecar/');
    const ps = text('scripts/build-windows-local.ps1');
    const configs = ps.slice(ps.indexOf('$configs = @('));
    expect(configs.slice(0, configs.indexOf('\n'))).toContain('tauri.visio.conf.json');
    // Laid before either build, not only the standard one.
    const lay = ps.indexOf('node scripts/windows-libvisio.mjs');
    expect(lay).toBeGreaterThan(-1);
    expect(ps.slice(0, lay)).not.toMatch(/if \(\$Offline\)\s*\{[^}]*$/);
    expect(lay).toBeLessThan(ps.indexOf('npm run tauri build'));
  });

  it('leaves the CI offline job switched off', () => {
    const yml = text('.github/workflows/build.yml');
    const job = yml.slice(yml.indexOf('  bundle-windows-offline:'));
    expect(job.slice(0, job.indexOf('runs-on:'))).toMatch(/\n\s+if: false\n/);
  });
});
