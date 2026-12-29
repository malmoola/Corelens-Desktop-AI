/**
 * The local macOS build reproduces the CI macOS bundle job: the same Rust
 * targets, the same tauri target and configs and the same release-file
 * renaming, with no second program laid into the app by either. This reads
 * both and fails when one moves without the other. It also holds the script
 * to what macOS's own bash 3.2 can run and to never printing a key, a
 * password or a token.
 */
import { readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

const text = (name) => readFileSync(new URL(`../${name}`, import.meta.url), 'utf8');

const script = text('scripts/build-macos-local.sh');
const workflow = text('.github/workflows/build.yml');
/** The bundle-macos job, from its key to the next job at the same depth. */
const job = (() => {
  const start = workflow.indexOf('\n  bundle-macos:\n');
  expect(start).toBeGreaterThan(-1);
  const rest = workflow.slice(start + 1);
  const next = rest.slice(1).search(/\n {2}[a-z][\w-]*:\n/);
  return next === -1 ? rest : rest.slice(0, next + 1);
})();

const configs = (s) => [...new Set(s.match(/src-tauri\/tauri\.[\w.]+\.conf\.json/g) ?? [])].sort();
/** The script's value for `name="..."` or `name='...'`. */
const value = (name) => script.match(new RegExp(`^${name}=(["'])(.*)\\1$`, 'm'))?.[2];

describe('scripts/build-macos-local.sh', () => {
  it('needs the same Rust targets as the CI macOS job', () => {
    const ci = job.match(/targets:\s*([\w,-]+)/)?.[1].split(',').sort();
    expect(ci).toEqual(['aarch64-apple-darwin', 'x86_64-apple-darwin']);
    expect(value('rust_targets')?.split(' ').sort()).toEqual(ci);
  });

  it('builds the same tauri target as the CI macOS job', () => {
    const ci = [...job.matchAll(/tauri (?:build|bundle) -- --target ([\w-]+)/g)].map((m) => m[1]);
    expect(new Set(ci)).toEqual(new Set(['universal-apple-darwin']));
    expect(value('tauri_target')).toBe('universal-apple-darwin');
    expect(script).toContain('npm run tauri build -- --target "$tauri_target" ${configs[@]+"${configs[@]}"}');
    // Bundled from what was built, as the job bundles it.
    expect(job).toContain('npm run tauri bundle -- --target universal-apple-darwin');
    expect(script).toContain('npm run tauri bundle -- --target "$tauri_target" ${bundle_configs[@]+"${bundle_configs[@]}"}');
  });

  it('merges the same tauri configs as the CI macOS job', () => {
    expect(configs(job)).toEqual(['src-tauri/tauri.updater.conf.json']);
    expect(configs(script)).toEqual(configs(job));
    // The Mac build carries no Visio converter and no offline WebView2.
    expect(script).not.toContain('tauri.visio.conf.json');
    expect(script).not.toContain('tauri.offline.conf.json');
  });

  it('signs ad hoc without an identity, with the same config as CI', () => {
    const adhoc = value('adhoc_config');
    expect(adhoc).toBe('{"bundle":{"macOS":{"signingIdentity":"-"}}}');
    expect(job).toContain(`'${adhoc}'`);
  });

  it('renames the release files as CI does', () => {
    const dirs = 'target/universal-apple-darwin/release/bundle/dmg target/universal-apple-darwin/release/bundle/macos';
    expect(job).toContain(`node scripts/asset-names.mjs ${dirs}`);
    expect(value('bundle')).toBe('target/$tauri_target/release/bundle');
    expect(script).toContain('run node scripts/asset-names.mjs "$bundle/dmg" "$bundle/macos"');
  });

  // The app holds one program, its own: nothing is installed or laid
  // beside it before the build, by the job or by the script.
  it('lays no second program into the app, as CI lays none', () => {
    expect(job).not.toMatch(/setup-python|sidecar/i);
    expect(script).not.toMatch(/sidecar|python/i);
    // What is checked of the built app is its own signature.
    expect(job).toContain('codesign --verify --deep --strict --verbose=1 "$app"');
    expect(script).toContain('run codesign --verify --deep --strict --verbose=1 "$app"');
  });

  // What is built here is handed out as the job's is, and is searched for
  // secrets the same way, before its signature is checked or it is named
  // as ready.
  it('searches the app for secrets as the CI job does, and compiles none in', () => {
    expect(job).toContain('node scripts/no-secrets-in-build.mjs "$app"');
    expect(script).toContain('run node scripts/no-secrets-in-build.mjs "$app"\n');
    const searched = script.indexOf('run node scripts/no-secrets-in-build.mjs "$app"\n');
    expect(searched).toBeGreaterThan(script.indexOf('run npm run tauri build'));
    // Before that, the program and the page it carries, ahead of the
    // bundler that signs the app and sends it to Apple.
    const first = 'node scripts/no-secrets-in-build.mjs "target/$tauri_target/release/corelens-desktop-ai" dist\n';
    expect(job).toContain('node scripts/no-secrets-in-build.mjs target/universal-apple-darwin/release/corelens-desktop-ai dist\n');
    expect(script.indexOf(`run ${first}`)).toBeGreaterThan(script.indexOf('run npm run tauri build'));
    expect(script.indexOf(`run ${first}`)).toBeLessThan(script.indexOf('run npm run tauri bundle'));
    expect(searched).toBeLessThan(script.indexOf('run codesign --verify'));
    const named = script.match(/^export NO_SECRETS_VALUES=(.*)$/m)?.[1].split(',') ?? [];
    expect(named).toEqual(expect.arrayContaining(['TAURI_SIGNING_PRIVATE_KEY', 'TAURI_SIGNING_PRIVATE_KEY_PASSWORD']));
    // Nothing but the build's own flags is handed to the compiler.
    expect(script).not.toMatch(/Authorization|Bearer/);
    const windows = text('scripts/build-windows-local.ps1');
    expect(windows).toContain('node scripts/no-secrets-in-build.mjs $exe $page\nCheck "the search of the build for secrets"');
    expect(windows.indexOf('node scripts/no-secrets-in-build.mjs $exe')).toBeGreaterThan(windows.indexOf('Check "tauri build"'));
    expect(windows.indexOf('node scripts/no-secrets-in-build.mjs $exe')).toBeLessThan(windows.indexOf('Step "Certificates, scan and checksums"'));
  });

  it('runs the Mac-only tests the CI job runs', () => {
    const ci = [...job.matchAll(/run: (cargo test [^\n]+)/g)].map((m) => m[1].trim());
    expect(ci.length).toBeGreaterThan(0);
    for (const t of ci) expect(script).toContain(`run ${t}\n`);
  });

  it('runs on the bash 3.2 macOS ships', () => {
    expect(script).not.toMatch(/\b(mapfile|readarray|declare -A|local -n)\b/);
    expect(script).not.toMatch(/\$\{\w+(,,|\^\^)\}/);
    // An array that may be empty is expanded only through ${a[@]+...}: the
    // list of configs is empty with an identity, no updater key and no SBOM.
    expect(script).toContain('${configs[@]+"${configs[@]}"}');
    expect(script).not.toMatch(/(?<!\+)"\$\{\w+\[@\]\}"/);
  });

  it('never traces or prints a secret', () => {
    expect(script).not.toMatch(/^\s*set -[a-z]*x/m);
    const secrets = /\$\{?(TAURI_SIGNING_PRIVATE_KEY|TAURI_SIGNING_PRIVATE_KEY_PASSWORD|APPLE_API_KEY|APPLE_API_ISSUER|APPLE_PASSWORD)\b/;
    for (const line of script.split('\n')) {
      if (/^\s*(say|warn|fail|echo|missing)\b/.test(line)) expect(line).not.toMatch(secrets);
    }
  });
});
