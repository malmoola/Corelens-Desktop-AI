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
 * a build to be compiled in, and each build is searched for a token, a
 * password and a private key before anything of it is uploaded. What makes
 * a download safe to install is its signature, checked against the key in
 * the build's configuration.
 *
 * The build's workflow is held here as well: an installer a scan flagged is
 * uploaded nowhere, a pull request never runs on a self-hosted runner, and
 * no job that can run on one is given a secret.
 */
const root = fileURLToPath(new URL('../..', import.meta.url));
// LF line ends however the checkout wrote them, so the scans below match.
const read = (p: string) => readText(join(root, p));

const build = read('.github/workflows/build.yml');
const PUBLIC = 'Ritaj-LLC/corelens-desktop-ai-public';
// Where the installers were kept before. Put together here, so that this
// file is not one of the places that name it.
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
    for (const file of ['src-tauri/src/updater.rs', 'src-tauri/src/goback.rs']) {
      const source = read(file);
      const code = file.endsWith('updater.rs') ? source.slice(0, source.indexOf('#[cfg(test)]')) : source;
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

  it('names the installers at their public address, and the former place in the release script alone', () => {
    const program = read('scripts/update-manifest.mjs');
    expect(program).toContain(`export const PUBLIC_REPO = '${PUBLIC}';`);
    expect(program).toContain('return `https://github.com/${repo}/releases/download/v${version}/${encodeURIComponent(name)}`;');
    // The public repository is written down once among the release's tools.
    const publish = read('scripts/publish-update.sh');
    expect(publish).not.toContain(PUBLIC);
    expect(publish).toContain('public="$(node "$here/scripts/update-manifest.mjs" --public-repository)"');
    // The former place: where copies of earlier versions still download
    // from, and what an address written by an earlier release is known by.
    const naming = [...under('.github'), ...under('scripts'), ...under('src'), ...under('src-tauri/src'), ...under('docs'), ...under('resources/diagnose'), 'resources/hosts.json', 'README.md', 'BUILD_NOTES_WINDOWS.md', 'src-tauri/tauri.conf.json']
      .filter((file) => statSync(join(root, file)).size < 2_000_000)
      .filter((file) => read(file).includes(FORMER));
    expect(naming.sort()).toEqual(['scripts/publish-update.sh', 'scripts/update-manifest.mjs']);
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

  it('puts the files in the former place and in the public one, the same way', () => {
    expect(publish).toContain('set -euo pipefail');
    expect(publish).toContain(`former="${FORMER}"`);
    expect(publish).toContain('sha256sum --check --ignore-missing SHA256SUMS.txt');
    inOrder([
      'put_files() {',
      // Checked before anything is put anywhere.
      '(cd "$work" && sha256sum --check --ignore-missing SHA256SUMS.txt)',
      'put_files "$former" "$version" auto "${files[@]}"',
      'put_files "$public" "$version" auto "${files[@]}"',
      // The update file names the public release's own files.
      'gh api "repos/$public/releases/tags/v$version"',
      'node "$here/scripts/update-manifest.mjs" "$work/latest.json" "$work/assets.json" "$public" > "$work/published.json"',
    ]);
    // One way of uploading, used for every place: a file already there
    // whole and the same is left alone, so a second run changes nothing.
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

  it('makes the version before public, checked, before the file that names it is published', () => {
    inOrder([
      'git -C "$updates" pull --quiet --ff-only origin main',
      'node "$here/scripts/update-manifest.mjs" --to-keep "$updates/corelens-desktop-ai" "$work/published.json" > "$work/to-keep.txt"',
      // From the former place, only a finished upload with a digest to check against.
      'there="$(asset_there "$former" "$of" "$name")"',
      '"uploaded sha256:"*) ;;',
      'gh release download "v$of" -R "$former" -p "$name" -D "$work/before"',
      '[ "uploaded $sum" = "$there" ] || {',
      'put_files "$public" "$before_version" false "${before_files[@]}"',
      // And there, whole, with that content.
      'there="$(asset_there "$public" "$before_version" "$name")"',
      '[ "$there" = "uploaded $sum" ] || {',
      'node "$here/scripts/update-manifest.mjs" --put ',
      'push --quiet origin main',
    ]);
  });

  it('keeps the version before at the address in the same commit as the new one', () => {
    // One program decides which file goes where, and is told --older as the script was.
    const put = 'node "$here/scripts/update-manifest.mjs" --put "$updates/corelens-desktop-ai" "$work/published.json" ${older:+"$older"}';
    expect(publish).toContain(put);
    // The file and the folder of what came before are added after it and
    // before the one commit and the one push.
    inOrder([put, 'add corelens-desktop-ai/latest.json', 'add corelens-desktop-ai/before\n', 'commit --quiet -m "Corelens Desktop AI $version"', 'push --quiet origin main']);
    expect(publish.match(/ commit /g)?.length).toBe(1);
    expect(publish.match(/ push /g)?.length).toBe(1);
    // The script itself writes no file there: nothing beside that program does.
    expect(publish).not.toMatch(/\b(cp|mv)\b[^\n]*(latest\.json|before\/)/);
    expect(publish).not.toContain('previous.json');
    // The application asks the same folder at the same place, one file for
    // each version, named as the program names it.
    const goback = read('src-tauri/src/goback.rs');
    expect(goback).toContain('pub const BEFORE_FOLDER: &str = "corelens-desktop-ai/before";');
    expect(goback).toContain('Some(format!("https://{host}/{BEFORE_FOLDER}/{version}.json"))');
    expect(goback).not.toContain('previous.json');
    const program = read('scripts/update-manifest.mjs');
    expect(program).toContain("export const BEFORE = 'before';");
    expect(program).toContain("return `${BEFORE}/${numbers.join('.')}.json`;");
    expect(program).not.toContain('previous.json');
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
      expect(step).toMatch(/node scripts\/no-secrets-in-build\.mjs "?(\$built|\$app|target\/release\/corelens-desktop-ai\.exe)"?\n?/);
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

  it('searches the program the Windows installer carries and everything in the Mac application', () => {
    expect(the('bundle')).toContain('built=target/release/corelens-desktop-ai\n');
    expect(the('bundle')).toContain('if [ -f "$built.exe" ]; then built="$built.exe"; fi');
    const mac = steps(the('bundle-macos')).find((s) => s.startsWith('name: No secret in the build'))!;
    expect(mac).toContain('app=$(ls -d target/universal-apple-darwin/release/bundle/macos/*.app | head -1)');
  });

  it('uploads no installer a scan flagged, and a detection still fails the job and names the engine', () => {
    for (const file of under('.github')) {
      expect(read(file), file).not.toMatch(/FLAGGED|do-not-install/);
    }
    // Nothing is uploaded once a step has failed.
    for (const [name, job] of Object.entries(all)) {
      for (const step of steps(job).filter((s) => /upload-artifact/.test(s))) {
        if (/\$\{\{ runner\.temp \}\}|logs?\b|results/i.test(step) && !/\.(exe|dmg|msi|AppImage|deb|tar\.gz)\b/.test(step)) continue;
        expect(step, name).not.toMatch(/if: [^\n]*(failure|always)\(\)/);
      }
    }
    const scan = steps(the('bundle')).find((s) => s.startsWith('name: VirusTotal'))!;
    expect(scan).toContain('./.github/actions/virustotal/scan.ps1 -Path $exe.FullName');
    expect(scan).toContain('if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }');
    expect(scan).not.toMatch(/continue-on-error/);
    const script = read('.github/actions/virustotal/scan.ps1');
    expect(script).toContain('if (($s.malicious + $s.suspicious) -gt 0) {');
    expect(script).toContain('Write-Host "::error title=VirusTotal::flagged by $named"');
    expect(script).toMatch(/\$_\.engine_name/);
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
