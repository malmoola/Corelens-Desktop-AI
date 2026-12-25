/**
 * The offline Windows installer is the standard build with one more config
 * merged over it. Tauri merges `--config` files as JSON merge patches
 * (objects merge key by key, arrays and scalars are replaced), in the order
 * given. This checks that the merge the local build script asks for keeps the
 * Visio converter and switches the WebView2 mode, and that the script and the
 * CI job stay as intended. It also holds the installer's hook, which clears
 * what an earlier version installed and this one does not.
 */
import { existsSync, readFileSync } from 'node:fs';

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
  const standard = merged('tauri.conf.json', 'tauri.visio.conf.json');
  const offline = merged('tauri.conf.json', 'tauri.visio.conf.json', 'tauri.offline.conf.json');

  it('keeps the online bootstrapper in the standard build', () => {
    expect(standard.bundle.windows.webviewInstallMode.type).toBe('downloadBootstrapper');
  });

  it('bundles WebView2 inside the installer', () => {
    expect(offline.bundle.windows.webviewInstallMode.type).toBe('offlineInstaller');
  });

  it('keeps the Visio converter and every other resource', () => {
    expect(offline.bundle.resources['visio/']).toBe('visio/');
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

  it('is what build-windows-local.ps1 -Offline merges, the Visio config first', () => {
    const ps = text('scripts/build-windows-local.ps1');
    expect(ps).toMatch(/\[switch\]\$Offline/);
    // From where the list of configs is made, not from the comment above it.
    const from = ps.indexOf('$configs = @(');
    expect(from).toBeGreaterThan(-1);
    const visio = ps.indexOf('tauri.visio.conf.json', from);
    const off = ps.indexOf('tauri.offline.conf.json', from);
    expect(visio).toBeGreaterThan(-1);
    expect(off).toBeGreaterThan(visio);
    expect(ps).toContain('--bundles nsis @configs @extra');
  });

  it('ships the Visio converter in the standard and the offline installer alike', () => {
    expect(standard.bundle.resources['visio/']).toBe('visio/');
    expect(offline.bundle.resources['visio/']).toBe('visio/');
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

/**
 * Versions up to 2.31.0 installed a second program, a private copy of
 * Python, in a `sidecar` folder of the installation directory. No build
 * carries it now, and an update only copies the new version's files over
 * the old ones, so the installer removes that folder itself.
 */
describe('what an earlier version installed and this one does not', () => {
  const standard = merged('tauri.conf.json', 'tauri.visio.conf.json');
  const offline = merged('tauri.conf.json', 'tauri.visio.conf.json', 'tauri.offline.conf.json');

  it('is carried by no build: no config ships a sidecar folder or a second program', () => {
    for (const config of [standard, offline]) {
      expect(Object.keys(config.bundle.resources).filter((k) => /sidecar/i.test(k))).toEqual([]);
      expect(Object.values(config.bundle.resources).filter((v) => /sidecar/i.test(v))).toEqual([]);
      expect(config.bundle.externalBin ?? null).toBeNull();
    }
    expect(existsSync(new URL('../src-tauri/tauri.sidecar.conf.json', import.meta.url))).toBe(false);
    for (const script of ['scripts/build-windows-local.ps1', 'scripts/build-macos-local.sh', '.github/workflows/build.yml']) {
      expect(text(script), script).not.toContain('tauri.sidecar.conf.json');
    }
  });

  it('is removed by the installer after it has copied the new files, in both installers', () => {
    for (const config of [standard, offline]) {
      const hooks = config.bundle.windows.nsis.installerHooks;
      // Relative to src-tauri, where the bundler runs.
      expect(hooks).toBe('./windows/hooks.nsh');
      expect(existsSync(new URL(`../src-tauri/${hooks}`, import.meta.url))).toBe(true);
    }
    // Every machine, as before: the hook did not replace the install mode.
    expect(standard.bundle.windows.nsis.installMode).toBe('perMachine');
    const nsh = text('src-tauri/windows/hooks.nsh');
    const after = nsh.match(/^!macro NSIS_HOOK_POSTINSTALL\n([\s\S]*?)^!macroend$/m)?.[1] ?? '';
    const commands = after.split('\n').map((l) => l.trim()).filter((l) => l && !l.startsWith(';'));
    // That folder inside the installation directory, and the catalogs an
    // earlier version carried and this one does not (every catalog left in
    // that folder is read at each collection), and nothing else.
    expect(commands).toEqual([
      'RMDir /r "$INSTDIR\\sidecar"',
      'Delete "$INSTDIR\\catalog\\meraki.yaml"',
      'Delete "$INSTDIR\\catalog\\esxi.yaml"',
      'Delete "$INSTDIR\\catalog\\windows.yaml"',
    ]);
    for (const gone of ['meraki', 'esxi', 'windows']) {
      expect(existsSync(new URL(`../resources/catalog/${gone}.yaml`, import.meta.url))).toBe(false);
    }
    // Not before the install: that hook runs before the installer has
    // checked that the application is closed.
    expect(nsh).not.toMatch(/^!macro NSIS_HOOK_PREINSTALL/m);
    // Read by the installer's compiler as plain text.
    expect(/^[\x09\x0a\x20-\x7e]*$/.test(nsh)).toBe(true);
  });
});
