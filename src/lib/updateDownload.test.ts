import { existsSync, readdirSync, statSync } from 'fs';
import { join } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

/**
 * How a copy downloads its updates, and what a build may hold.
 *
 * The installers of a release are public files: release assets of the
 * public repository, fetched with no credential. Nothing secret is given to
 * a build to be compiled in, and each build, with the page it carries, is
 * searched for a token, a password and a private key before anything of it
 * is uploaded, and on a Mac before it is sent to Apple. What makes
 * a download safe to install is its signature, checked against the key in
 * the build's configuration.
 *
 * The build's workflow is held here as well: an installer a scan flagged is
 * uploaded nowhere (but kept for a false-alarm report when a run by hand asks),
 * a pull request never runs on a self-hosted runner, no
 * job that can run on one is given a secret or keeps the workflow's token
 * in its checkout, and that token may only read unless a job says more.
 */
const root = fileURLToPath(new URL('../..', import.meta.url));
// LF line ends however the checkout wrote them, so the scans below match.
const read = (p: string) => readText(join(root, p));

const build = read('.github/workflows/build.yml');
const PUBLIC = 'Ritaj-LLC/corelens-desktop-ai-public';
// Where the installers were kept before, which nothing names any more. Put
// together here, so that this file does not name it either.
const FORMER = ['Ritaj-LLC', ['corelens-desktop-ai', 'installers'].join('-')].join('/');
// The names the credential had: in the build's environment and as a secret.
const CREDENTIAL = new RegExp(['CORELENS_UPDATE', 'UPDATE_DOWNLOAD'].map((n) => `${n}_TOKEN`).join('|'));

/** Every job of the workflow by its key, as its text. */
function jobs(): Record<string, string> {
  const from = build.indexOf('\njobs:\n');
  expect(from).toBeGreaterThan(-1);
  const body = build.slice(from + '\njobs:'.length);
  const starts = [...body.matchAll(/\n {2}([a-z][a-z0-9-]*):\n/g)];
  const out: Record<string, string> = {};
  starts.forEach((m, i) => {
    out[m[1] ?? ''] = body.slice(m.index, starts[i + 1]?.index);
  });
  return out;
}
/** One job of the workflow, which has to be there. */
function the(name: string): string {
  const job = jobs()[name];
  expect(job, name).toBeDefined();
  return job ?? '';
}
/** A job's steps, each as its text, in order. Comments are not steps. */
function steps(job: string): string[] {
  const at = job.indexOf('\n    steps:\n');
  expect(at).toBeGreaterThan(-1);
  const code = job
    .slice(at)
    .split('\n')
    .filter((l) => !/^\s*#/.test(l))
    .join('\n');
  return code.split(/\n {6}- /).slice(1);
}
/** A key of a job (`if`, `runs-on`), as written on its one line. */
function key(job: string, name: string): string | null {
  return job.match(new RegExp(`\\n {4}${name}: (.*)\\n`))?.[1] ?? null;
}
/** Every file under a folder of the project, by its path from the root. */
function under(folder: string): string[] {
  const dir = join(root, folder);
  if (!existsSync(dir)) return [];
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = `${folder}/${entry.name}`;
    if (entry.isDirectory()) return ['node_modules', 'target', 'dist', '.git'].includes(entry.name) ? [] : under(path);
    return entry.isFile() ? [path] : [];
  });
}

describe('how a copy downloads its updates', () => {
  it('is given no credential: none is named in a workflow, a build script or the source', () => {
    const where = [...under('.github'), ...under('scripts'), ...under('src-tauri/src'), 'BUILD_NOTES_WINDOWS.md', 'docs/SIGNING.md', 'README.md'];
    expect(where.length).toBeGreaterThan(40);
    for (const file of where) {
      if (statSync(join(root, file)).size > 2_000_000) continue;
      expect(read(file), file).not.toMatch(CREDENTIAL);
    }
    // What proved the credential worked is gone with it.
    expect(existsSync(join(root, '.github/actions/update-pass'))).toBe(false);
    expect(existsSync(join(root, '.github/workflows/update-pass-check.yml'))).toBe(false);
    for (const [name, job] of Object.entries(jobs())) {
      expect(job, name).not.toMatch(/update pass/i);
    }
  });

  it('compiles nothing in from the build\u2019s environment, and sends no header of its own', () => {
    for (const file of ['src-tauri/src/updater.rs']) {
      const source = read(file);
      const code = source.slice(0, source.indexOf('#[cfg(test)]'));
      expect(code.length, file).toBeGreaterThan(1000);
      expect(code, file).not.toMatch(/option_env!|env::var|AUTHORIZATION|Bearer|\.headers\b|set_sensitive/);
      // The one thing read at build time is the build's own version.
      expect([...code.matchAll(/\benv!\(([^)]*)\)/g)].map((m) => m[1]).filter((v) => v !== '"CARGO_PKG_VERSION"'), file).toEqual([]);
    }
    // No build script hands the compiler anything from the environment.
    for (const file of under('src-tauri').filter((f) => /(^|\/)build\.rs$/.test(f))) {
      expect(read(file), file).not.toMatch(/rustc-env|TOKEN|SECRET|PASSWORD/);
    }
  });

  it('installs only what the key in the build\u2019s configuration signed', () => {
    const conf = JSON.parse(read('src-tauri/tauri.conf.json')) as { plugins: { updater: Record<string, unknown> } };
    const updater = conf.plugins.updater;
    expect(typeof updater.pubkey).toBe('string');
    const key = Buffer.from(updater.pubkey as string, 'base64').toString('utf8');
    expect(key).toMatch(/^untrusted comment: minisign public key/);
    expect(key.trim().split('\n')[1]?.length).toBeGreaterThan(40);
    expect(Object.keys(updater).filter((k) => /dangerous|insecure/i.test(k))).toEqual([]);
    for (const file of under('src-tauri').filter((f) => /^src-tauri\/[^/]+\.json$/.test(f))) {
      expect(read(file), file).not.toMatch(/dangerous/i);
    }
    // Nothing in the application gives the updater another key.
    for (const file of under('src-tauri/src').filter((f) => f.endsWith('.rs'))) {
      expect(read(file), file).not.toMatch(/\.pubkey\(/);
    }
  });

  it('names the installers at their public address, and the former place nowhere', () => {
    const program = read('scripts/update-manifest.mjs');
    expect(program).toContain(`export const PUBLIC_REPO = '${PUBLIC}';`);
    expect(program).toContain('return `https://github.com/${repo}/releases/download/v${version}/${encodeURIComponent(name)}`;');
    // The public repository is written down once among the release's tools.
    const publish = read('scripts/publish-update.sh');
    expect(publish).not.toContain(PUBLIC);
    expect(publish).toContain('public="$(node "$here/scripts/update-manifest.mjs" --public-repository)"');
    // The former place is written to by nothing and named by nothing: every
    // copy, whichever version it is, downloads the public files.
    const searched = [...under('.github'), ...under('scripts'), ...under('src'), ...under('src-tauri/src'), ...under('docs'), ...under('e2e'), ...under('isolation'), ...under('resources/diagnose'), 'resources/hosts.json', 'README.md', 'BUILD_NOTES_WINDOWS.md', 'src-tauri/tauri.conf.json'].filter((file) => statSync(join(root, file)).size < 2_000_000);
    expect(searched.length).toBeGreaterThan(400);
    expect(searched.filter((file) => read(file).includes(FORMER))).toEqual([]);
  });
});

describe('the script that publishes a release\u2019s update', () => {
  const publish = read('scripts/publish-update.sh');
  const at = (text: string) => publish.indexOf(text);
  const inOrder = (parts: string[]) => {
    const found = parts.map(at);
    expect(found.map((n, i) => (n > -1 ? '' : parts[i])).filter(Boolean)).toEqual([]);
    expect([...found].sort((a, b) => a - b)).toEqual(found);
  };

  it('puts the files in the public place alone, checked first', () => {
    expect(publish).toContain('set -euo pipefail');
    inOrder([
      'put_files() {',
      // From the source repository's own release, checked before anything is put anywhere.
      'gh release download "v$version" -R "$source_repo" -D "$work"',
      '(cd "$work" && sha256sum --check --ignore-missing SHA256SUMS.txt)',
      'put_files "$public" "$version" "${files[@]}"',
      // The update file names the public release's own files.
      'gh api "repos/$public/releases/tags/v$version"',
      'node "$here/scripts/update-manifest.mjs" "$work/latest.json" "$work/assets.json" "$public" > "$work/published.json"',
    ]);
    // One place is written to, and one release is read from.
    expect([...publish.matchAll(/\n\s*put_files ("\$\w+")/g)].map((m) => m[1])).toEqual(['"$public"']);
    expect([...publish.matchAll(/gh release download "v\$\w+" -R ("\$\w+")/g)].map((m) => m[1]).sort()).toEqual(['"$repo"', '"$source_repo"']);
    expect([...publish.matchAll(/\n(\w+)="[A-Za-z0-9-]+\/[A-Za-z0-9-]+"\n/g)].map((m) => m[1])).toEqual(['source_repo']);
    // A file already there whole and the same is left alone, so a second
    // run changes nothing.
    expect(publish.match(/gh release upload /g)?.length).toBe(1);
    expect(publish.match(/gh release create /g)?.length).toBe(1);
    const put = publish.slice(at('put_files() {'), publish.indexOf('\n}\n', at('put_files() {')));
    expect(put).toContain('if [ "$there" = "uploaded $sum" ]; then');
    expect(put).toContain('cmp -s "$work/there/$name" "$file"');
    expect(put).toContain('echo "already there:');
    // The script holds and prints no credential.
    expect(publish).not.toMatch(CREDENTIAL);
    expect(publish).not.toMatch(/Authorization|Bearer|gh auth token/);
  });

  it('never publishes an empty file or one for another version', () => {
    inOrder([
      '[ "$said" = "$version" ] || { echo "the release\'s update file says',
      'wrote="$(said_by "$work/published.json")"',
      '[ "$wrote" = "$version" ] || { echo "the update file that was written says',
      'node "$here/scripts/update-manifest.mjs" --put ',
    ]);
  });

  it('writes the one file every copy asks, and nothing for the version before', () => {
    // One program decides what is written, and is told --older as the script was.
    const put = 'node "$here/scripts/update-manifest.mjs" --put "$updates/corelens-desktop-ai" "$work/published.json" ${older:+"$older"}';
    inOrder(['git -C "$updates" pull --quiet --ff-only origin main', put, 'add corelens-desktop-ai/latest.json', 'commit --quiet -m "Corelens Desktop AI $version"', 'push --quiet origin HEAD:main']);
    expect([...publish.matchAll(/git -C "\$updates" add (\S+)/g)].map((m) => m[1])).toEqual(['corelens-desktop-ai/latest.json']);
    // What the script does, without what it says of itself.
    const does = publish.split('\n').filter((line) => !/^\s*#/.test(line)).join('\n');
    expect(does.match(/ commit /g)?.length).toBe(1);
    expect(does.match(/ push /g)?.length).toBe(1);
    // The script itself writes no file there, and removes none: a file an
    // earlier release kept in that folder stays where it is.
    expect(publish).not.toMatch(/\b(cp|mv)\b[^\n]*latest\.json/);
    expect(publish).not.toMatch(/before\/|--to-keep|previous\.json/);
    expect(publish).not.toMatch(/git -C "\$updates" (rm|clean|reset|checkout)\b/);
    const program = read('scripts/update-manifest.mjs');
    expect(program).not.toMatch(/before\/|--to-keep|previous\.json/);
    // Nothing in the application asks for such a file.
    expect(existsSync(join(root, 'src-tauri/src/goback.rs'))).toBe(false);
    for (const file of under('src-tauri/src').filter((f) => f.endsWith('.rs'))) {
      expect(read(file), file).not.toContain('corelens-desktop-ai/before');
    }
  });

  it('pushes whenever the checkout is ahead of the address, not only after its own commit', () => {
    const tail = publish.slice(at('add corelens-desktop-ai/latest.json'));
    // The commit is made only when there is something to commit.
    const committed = tail.match(/if git -C "\$updates" diff --cached --quiet; then\n[^\n]*\nelse\n([^\n]*)\nfi\n/);
    expect(committed?.[1]).toBe('  git -C "$updates" commit --quiet -m "Corelens Desktop AI $version"');
    // The push is decided afterwards, by what the checkout holds that the
    // address does not: a commit whose push failed is pushed by the next run.
    const after = tail.slice((committed?.index ?? 0) + (committed?.[0].length ?? 0));
    expect(after).toContain('ahead="$(git -C "$updates" rev-list --count origin/main..HEAD)"\nif [ "$ahead" -gt 0 ]; then\n  git -C "$updates" push --quiet origin HEAD:main\n');
    expect(tail.slice(0, committed?.index ?? 0)).not.toMatch(/ push /);
    expect(committed?.[0]).not.toMatch(/ push /);
  });
});

describe('what a build is searched for before it is handed on', () => {
  const all = jobs();
  // Every job that builds what ships, with the secrets it holds that are
  // searched for by value.
  const bundles: Record<string, string[]> = {
    bundle: ['TAURI_SIGNING_PRIVATE_KEY', 'TAURI_SIGNING_PRIVATE_KEY_PASSWORD', 'WINDOWS_CERTIFICATE_PASSWORD', 'VIRUSTOTAL_API_KEY'],
    'bundle-windows-offline': ['WINDOWS_CERTIFICATE_PASSWORD'],
    'bundle-macos': ['TAURI_SIGNING_PRIVATE_KEY', 'TAURI_SIGNING_PRIVATE_KEY_PASSWORD', 'APPLE_CERTIFICATE_PASSWORD', 'APPLE_API_KEY_P8'],
  };

  it('is every build that ships: no other job bundles the application', () => {
    const bundling = Object.entries(all)
      .filter(([, job]) => /tauri build(?![^\n]*--no-bundle)/.test(steps(job).join('\n')))
      .map(([name]) => name);
    expect(bundling.sort()).toEqual(Object.keys(bundles).sort());
  });

  for (const [name, values] of Object.entries(bundles)) {
    it(`${name}: searched right after it is built, before anything is scanned or uploaded`, () => {
      const list = steps(the(name));
      const names = list.map((s) => s.match(/^name: (.*)\n/)?.[1] ?? s.split('\n')[0]);
      const built = list.findIndex((s) => /tauri build/.test(s));
      const searched = names.indexOf('No secret in the build');
      expect(built).toBeGreaterThan(-1);
      expect(searched).toBe(built + 1);
      const step = list[searched] ?? '';
      // Two things are searched: the program, and the page it carries.
      // The program holds the page compressed, where nothing is found.
      expect(step).toMatch(/node scripts\/no-secrets-in-build\.mjs ("\$built"|target\/universal-apple-darwin\/release\/corelens-desktop-ai|target\/release\/corelens-desktop-ai\.exe) dist$/m);
      // Nothing lets it fail without failing the job.
      expect(step).not.toMatch(/continue-on-error|\|\| true|\bif:/);
      // Each secret is named to be searched for, and is in the step's own environment.
      expect(step).toContain(`NO_SECRETS_VALUES: ${values.join(',')}\n`);
      for (const value of values) expect(step).toContain(`${value}: \${{ secrets.${value} }}\n`);
      // Every secret the job's steps are given by value is one of them, but
      // for a certificate, which is too large to search for and whose
      // private key is found by its form.
      const given = [...the(name).matchAll(/\$\{\{ secrets\.([A-Z0-9_]+) \}\}/g)].map((m) => m[1] ?? '');
      const unsearched = [...new Set(given)].filter((s) => !values.includes(s));
      expect(unsearched.filter((s) => !/_CERTIFICATE$|_API_KEY_ID$|_API_ISSUER_ID$/.test(s)), name).toEqual([]);
      for (const later of list.slice(0, searched)) {
        expect(later, name).not.toMatch(/upload-artifact|virustotal|gh release/i);
      }
      expect(list.slice(searched + 1).some((s) => /upload-artifact/.test(s))).toBe(true);
    });
  }

  it('searches the program the Windows installer carries, and the page beside it', () => {
    expect(the('bundle')).toContain('built=target/release/corelens-desktop-ai\n');
    expect(the('bundle')).toContain('if [ -f "$built.exe" ]; then built="$built.exe"; fi');
    // The page is built into dist/ by the build itself, and that folder is
    // what the application's configuration compiles in.
    const conf = JSON.parse(read('src-tauri/tauri.conf.json')) as { build: { frontendDist: string; beforeBuildCommand: string } };
    expect(conf.build.frontendDist).toBe('../dist');
    expect(conf.build.beforeBuildCommand).toBe('npm run build');
    // The local builds search the same two things.
    expect(read('scripts/build-windows-local.ps1')).toContain('$page = Join-Path $root "dist"\nnode scripts/no-secrets-in-build.mjs $exe $page\nCheck "the search of the build for secrets"');
    expect(read('scripts/build-macos-local.sh')).toContain('run node scripts/no-secrets-in-build.mjs "target/$tauri_target/release/corelens-desktop-ai" dist\n');
  });

  it('on a Mac, searches before the app is signed or sent to Apple, and the bundled application once more', () => {
    const list = steps(the('bundle-macos'));
    const names = list.map((s) => s.match(/^name: (.*)\n/)?.[1] ?? s.split('\n')[0]);
    const searched = names.indexOf('No secret in the build');
    expect(searched).toBeGreaterThan(0);
    // What is searched was compiled and not bundled: nothing was signed,
    // and nothing was sent to be notarized.
    expect(list[searched - 1]).toMatch(/\n\s+run: npm run tauri build -- --target universal-apple-darwin --no-bundle\n/);
    for (const earlier of list.slice(0, searched)) {
      expect(earlier).not.toMatch(/tauri bundle|notarytool|stapler|tauri build(?![^\n]*--no-bundle)/);
    }
    // The bundler, which signs the app and has Apple notarize it, comes next.
    const bundled = list.findIndex((s) => /tauri bundle|notarytool/.test(s));
    expect(bundled).toBe(searched + 1);
    const bundling = list[bundled] ?? '';
    expect(bundling).toContain('bundle() { npm run tauri bundle -- --target universal-apple-darwin ${extra[@]+"${extra[@]}"}; }');
    // It is made from what was searched. The application is compiled again
    // only where that did not work, and by then the notarization key is out
    // of the environment: what was not searched is never sent to Apple.
    const withoutKey = bundling.indexOf('unset APPLE_API_KEY APPLE_API_ISSUER APPLE_API_KEY_PATH');
    expect(withoutKey).toBeGreaterThan(-1);
    const rebuilt = [...bundling.matchAll(/\n\s+build\n/g)].map((m) => m.index);
    expect(rebuilt.length).toBe(1);
    for (const at of rebuilt) expect(at).toBeGreaterThan(withoutKey);
    expect(bundling.match(/tauri build/g)?.length).toBe(1);
    // Then the application as bundled, everything in it, for the same secrets.
    expect(names[bundled + 1]).toBe('No secret in the application');
    const again = list[bundled + 1] ?? '';
    expect(again).toContain('app=$(ls -d target/universal-apple-darwin/release/bundle/macos/*.app | head -1)');
    expect(again).toContain('node scripts/no-secrets-in-build.mjs "$app"\n');
    expect(again).not.toMatch(/continue-on-error|\|\| true|\bif:/);
    const values = list[searched]?.match(/NO_SECRETS_VALUES: (.*)\n/)?.[1];
    expect(values).toBeTruthy();
    expect(again).toContain(`NO_SECRETS_VALUES: ${values}\n`);
    for (const earlier of list.slice(0, bundled + 2)) expect(earlier).not.toMatch(/upload-artifact|gh release/);
    // The local build keeps the same order.
    const local = read('scripts/build-macos-local.sh');
    const order = [
      'run npm run tauri build -- --target "$tauri_target" ${configs[@]+"${configs[@]}"} --no-bundle\n',
      'run node scripts/no-secrets-in-build.mjs "target/$tauri_target/release/corelens-desktop-ai" dist\n',
      'run npm run tauri bundle -- --target "$tauri_target" ${bundle_configs[@]+"${bundle_configs[@]}"}\n',
      'run node scripts/no-secrets-in-build.mjs "$app"\n',
      'xcrun notarytool submit "$dmg"',
    ].map((part) => local.indexOf(part));
    expect(order.every((n) => n > -1)).toBe(true);
    expect([...order].sort((x, y) => x - y)).toEqual(order);
    // Its one full build is the one that bundles nothing.
    expect(local.match(/run npm run tauri build\b[^\n]*/g)).toEqual(['run npm run tauri build -- --target "$tauri_target" ${configs[@]+"${configs[@]}"} --no-bundle']);
  });

  it('uploads no installer a scan flagged, and a detection still fails the job and names the engine', () => {
    for (const file of under('.github')) {
      expect(read(file), file).not.toMatch(/FLAGGED|do-not-install/);
    }
    // Nothing is uploaded once a step has failed, with one exception: a
    // run by hand that asked for it keeps the installer its scan flagged,
    // so that the file can be reported to the engine's vendor as a false
    // alarm. Never on a tag, only after a detection, for seven days, and
    // under a name no release reads.
    const kept: string[] = [];
    for (const [name, job] of Object.entries(all)) {
      for (const step of steps(job).filter((s) => /upload-artifact/.test(s))) {
        if (/\$\{\{ runner\.temp \}\}|logs?\b|results/i.test(step) && !/\.(exe|dmg|msi|AppImage|deb|tar\.gz)\b/.test(step)) continue;
        if (name === 'bundle' && step.startsWith('name: Keep the flagged installer for a false-alarm report')) {
          kept.push(step);
          continue;
        }
        expect(step, name).not.toMatch(/if: [^\n]*(failure|always)\(\)/);
      }
    }
    expect(kept).toHaveLength(1);
    expect(kept[0]).toContain("if: ${{ failure() && steps.scan.outputs.flagged == 'true' && github.event_name == 'workflow_dispatch' && inputs.keep_for_review }}\n");
    expect(kept[0]).toContain('name: corelens-windows-for-review-${{ github.run_id }}\n');
    expect(kept[0]).toContain('retention-days: 7');
    expect(build).toMatch(/\n {6}keep_for_review:\n(?: {8}[^\n]*\n)*? {8}default: false\n/);
    expect(build.match(/corelens-windows-for-review/g)).toHaveLength(1);
    expect(build.match(/inputs\.keep_for_review/g)).toHaveLength(1);
    const scan = steps(the('bundle')).find((s) => s.startsWith('name: VirusTotal'))!;
    expect(scan).toContain('./.github/actions/virustotal/scan.ps1 -Path $exe.FullName');
    expect(scan).toContain('if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }');
    expect(scan).not.toMatch(/continue-on-error/);
    const script = read('.github/actions/virustotal/scan.ps1');
    expect(script).toContain('if (($s.malicious + $s.suspicious) -gt 0) {');
    expect(script).toContain('Write-Host "::error title=VirusTotal::flagged by $named"');
    expect(script).toMatch(/\$_\.engine_name/);
  });

  it('publishes the Mac version alone when the scan, and nothing but the scan, failed the Windows build', () => {
    const bundle = the('bundle');
    const release = the('release');
    // A detection has an exit code of its own, which no other failure of
    // the scan has.
    const script = read('.github/actions/virustotal/scan.ps1');
    expect(script).toContain('function Fail([string]$m) { Write-Host "::error title=VirusTotal::$m"; exit 1 }');
    expect(script.match(/exit 3\b/g)).toHaveLength(1);
    const detection = script.slice(script.indexOf('if (($s.malicious + $s.suspicious) -gt 0) {'));
    expect(detection.slice(0, detection.indexOf('\n}\n'))).toMatch(/\n {2}exit 3$/);
    // The scan step says so, and it is the one step of the whole workflow
    // that can: only on that code, and the job still fails right after.
    const scan = steps(bundle).find((s) => s.startsWith('name: VirusTotal'))!;
    expect(scan).toContain('\n        id: scan\n');
    expect(scan).toContain('if ($LASTEXITCODE -eq 3) { "flagged=true" >> $env:GITHUB_OUTPUT }\n            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }');
    expect(build.match(/flagged=/g)).toHaveLength(1);
    expect(bundle).toContain('\n    outputs:\n      flagged: ${{ steps.scan.outputs.flagged }}\n');
    expect(steps(bundle).filter((s) => /\n {8}id: scan\n/.test(s))).toHaveLength(1);
    // Nothing lets a step or a job fail without failing: not here, and
    // not in the job that publishes.
    const code = (job: string) => job.split('\n').filter((l) => !/^\s*#/.test(l)).join('\n');
    for (const job of [bundle, the('bundle-macos'), release]) expect(code(job)).not.toMatch(/continue-on-error/);
    // The release runs after a whole success, or after a Windows failure
    // that the scan step marked; the Mac build must have succeeded either
    // way, and a failure not marked publishes nothing.
    expect(key(release, 'needs')).toBe('[bundle, bundle-macos]');
    expect(key(release, 'if')).toBe("${{ !cancelled() && startsWith(github.ref, 'refs/tags/v') && needs.bundle-macos.result == 'success' && (needs.bundle.result == 'success' || (needs.bundle.result == 'failure' && needs.bundle.outputs.flagged == 'true')) }}");
    // The Windows files are fetched only from a Windows build that
    // succeeded, and the release is written without them otherwise.
    const list = steps(release);
    const windows = list.filter((s) => /corelens-windows-v/.test(s));
    expect(windows).toHaveLength(1);
    expect(windows[0]).toContain("if: steps.ver.outputs.exists == 'false' && needs.bundle.result == 'success'\n");
    const written = list.find((s) => s.startsWith('name: Write latest.json and the notes'))!;
    expect(written).toContain("--out release ${{ needs.bundle.result != 'success' && '--without-windows' || '' }} >");
    // What that writes: no Windows platform, and the line the notes begin with.
    const manifest = read('scripts/release-manifest.mjs');
    expect(manifest).toContain("export const NO_WINDOWS = 'The Windows installer of this version is not available.");
    expect(manifest).toContain("const withoutWindows = process.argv.includes('--without-windows');");
    // No step of the release reaches for a Windows installer another way.
    for (const step of list) {
      if (step === windows[0]) continue;
      expect(step).not.toMatch(/setup\.exe|dl\/windows|download-artifact[^\n]*\n[^]*corelens-windows/);
    }
  });
});

describe('the self-hosted runners', () => {
  const all = jobs();
  const NEVER_A_PULL_REQUEST = "github.event_name != 'pull_request' && github.event_name != 'pull_request_target' && ";
  // A job whose runner is written down as a self-hosted one.
  const fixed = Object.entries(all).filter(([, job]) => /self-hosted/.test(key(job, 'runs-on') ?? ''));
  // A job whose runner the plan chooses.
  const chosen = Object.entries(all).filter(([, job]) => /needs\.plan\.outputs\.linux/.test(key(job, 'runs-on') ?? ''));

  it('are found: three jobs always on one, and the test job where the plan says', () => {
    expect(fixed.map(([name]) => name).sort()).toEqual(['bench', 'harnesses', 'nightly-sim']);
    expect(chosen.map(([name]) => name)).toEqual(['test']);
    // No other job names a runner that is not GitHub's.
    for (const [name, job] of Object.entries(all)) {
      if (fixed.some(([n]) => n === name) || chosen.some(([n]) => n === name)) continue;
      expect(key(job, 'runs-on'), name).toMatch(/^(ubuntu-latest|windows-latest|macos-latest|\$\{\{ matrix\.os \}\})$/);
      if (key(job, 'runs-on') === '${{ matrix.os }}') expect(job, name).not.toMatch(/os: \[?self-hosted|- self-hosted/);
    }
    for (const other of under('.github/workflows').filter((f) => !f.endsWith('/build.yml'))) {
      expect(read(other), other).not.toMatch(/self-hosted/);
    }
  });

  it('never run a pull request', () => {
    for (const [name, job] of fixed) {
      const condition = key(job, 'if');
      expect(condition, name).not.toBeNull();
      // First in a chain of `&&`, so nothing after it can let one through.
      expect(condition!.startsWith(`\${{ ${NEVER_A_PULL_REQUEST}`), name).toBe(true);
      expect(condition!.slice(`\${{ ${NEVER_A_PULL_REQUEST}`.length), name).not.toMatch(/^[^(]*\|\|/);
    }
    // The job the plan places: a pull request goes to GitHub's runner
    // whatever the plan answered.
    for (const [name, job] of chosen) {
      expect(key(job, 'runs-on'), name).toBe(`\${{ matrix.os == 'ubuntu-latest' && ${NEVER_A_PULL_REQUEST}fromJSON(needs.plan.outputs.linux) || matrix.os }}`);
      expect(job).toMatch(/\n {8}os: \$\{\{ [^\n]*'\["ubuntu-latest"/);
    }
    // And the plan answers GitHub's runner for one, before it asks anything else.
    const pick = steps(the('plan')).find((s) => s.startsWith('name: Pick the Linux runner'))!;
    expect(pick).toContain('EVENT: ${{ github.event_name }}');
    const run = pick.slice(pick.indexOf('run: |'));
    const first = run.indexOf('if [ "$EVENT" = "pull_request" ] || [ "$EVENT" = "pull_request_target" ]; then\n');
    expect(first).toBeGreaterThan(-1);
    expect(run.slice(0, first)).not.toMatch(/use_own=true/);
    expect(run.slice(first).split('\n')[1]).toMatch(/^\s*why="a pull request never runs on the self-hosted runner"$/);
    expect(run.slice(first).split('\n')[2]).toMatch(/^\s*elif /);
    expect(run).not.toMatch(/SAME_REPO|head\.repo/);
    expect(key(the('plan'), 'runs-on')).toBe('ubuntu-latest');
  });

  it('are given no secret', () => {
    for (const [name, job] of [...fixed, ...chosen]) {
      expect(job, name).not.toMatch(/secrets\./);
      expect(job, name).not.toMatch(/secrets: inherit/);
    }
    // No secret is set for the whole workflow, which every job would be given.
    const top = build.slice(0, build.indexOf('\njobs:\n'));
    expect(top).not.toMatch(/secrets\./);
  });

  it('keep no token of the workflow: it may only read, and no checkout there holds it', () => {
    // For the whole workflow the token reads the repository and does
    // nothing else, whatever the repository's own default is.
    const top = build.slice(0, build.indexOf('\njobs:\n'));
    expect(top.match(/\npermissions:\n((?: {2}[^\n]+\n)+)/)?.[1]).toBe('  contents: read\n');
    // Two jobs say what more they need, and one of them alone may write.
    const own = Object.entries(all).filter(([, job]) => /\n {4}permissions:/.test(job));
    expect(own.map(([name]) => name).sort()).toEqual(['plan', 'release']);
    expect(the('plan')).toMatch(/\n {4}permissions:\n {6}actions: read\n {6}contents: read\n/);
    expect(the('release')).toMatch(/\n {4}permissions:\n {6}contents: write\n(?! {6})/);
    for (const [name, job] of Object.entries(all)) {
      if (name !== 'release') expect(job, name).not.toMatch(/^\s+[a-z-]+: write\s*$/m);
      expect(job, name).not.toMatch(/permissions: write-all/);
    }
    expect(key(the('release'), 'runs-on')).toBe('ubuntu-latest');
    // A checkout on a runner that is kept between runs leaves no token in
    // its git configuration.
    for (const [name, job] of [...fixed, ...chosen]) {
      const checkouts = steps(job).filter((s) => /^uses: actions\/checkout@/.test(s));
      expect(checkouts.length, name).toBe(1);
      for (const checkout of checkouts) {
        expect(checkout, name).toMatch(/\n {8}with:\n(?: {10}[^\n]*\n)* {10}persist-credentials: false\n/);
      }
      // Nothing there hands the token to a step by name either.
      expect(job, name).not.toMatch(/github\.token|GITHUB_TOKEN|GH_TOKEN/);
    }
  });

  it('need no root: a job there installs nothing with sudo', () => {
    for (const [name, job] of fixed) {
      expect(steps(job).join('\n'), name).not.toMatch(/\bsudo\b/);
    }
    // Where the plan places the job, a step that uses sudo runs on GitHub's runner only.
    for (const [name, job] of chosen) {
      for (const step of steps(job).filter((s) => /\bsudo\b/.test(s))) {
        // The whole step, or the lines before its first sudo.
        const whole = /\n {8}if: [^\n]*runner\.environment == 'github-hosted'/.test(step);
        const before = step.slice(0, step.search(/\bsudo\b/));
        const guarded = /if \[ "\$\{\{ runner\.environment \}\}" != "github-hosted" \]; then\n[^\n]*::error::[^\n]*\n\s+exit 1\n\s+fi\n\s*$/.test(before);
        expect(whole || guarded, `${name}: ${step.split('\n')[0]}`).toBe(true);
      }
    }
    expect(build).toContain("# The self-hosted runner's user must have no sudo and no other way to\n");
  });
});
