import { join } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

/**
 * The pass a copy shows to download its updates.
 *
 * The installers of a release are kept where the public cannot fetch them,
 * and a release build compiles in a read-only pass for that one place. What
 * may be done with the pass is small and is held here: it is given to the
 * build and to the step that proves it works, printed nowhere, and shown by
 * the application to the installers' own address and to nothing else.
 */
const root = fileURLToPath(new URL('../..', import.meta.url));
// LF line ends however the checkout wrote them, so the scans below match.
const read = (p: string) => readText(join(root, p));

const build = read('.github/workflows/build.yml');
const INSTALLERS = 'Ritaj-LLC/corelens-desktop-ai-installers';

/** A job's text, from its key to the next job. */
function job(name: string): string {
  const from = build.indexOf(`\n  ${name}:\n`);
  expect(from, name).toBeGreaterThan(-1);
  const next = build.slice(from + 1).search(/\n {2}[a-z][a-z-]*:\n/);
  return build.slice(from, next === -1 ? undefined : from + 1 + next);
}
/** A step's text within a job, from its name to the next step. */
function step(within: string, name: string): string {
  const from = within.indexOf(`- name: ${name}\n`);
  expect(from, name).toBeGreaterThan(-1);
  const next = within.indexOf('\n      - name: ', from + 1);
  return within.slice(from, next === -1 ? undefined : next);
}

describe('the pass a copy shows to download its updates', () => {
  const action = read('.github/actions/update-pass/action.yml');
  const check = read('.github/workflows/update-pass-check.yml');

  it('is given to the two builds and to the step that proves it, and to nothing else', () => {
    const uses = (text: string) => [...text.matchAll(/^.*secrets\.UPDATE_DOWNLOAD_TOKEN.*$/gm)].map((m) => m[0].trim());
    // Each build job: once to the proof, once to the build that compiles it in.
    expect(uses(build).sort()).toEqual([
      'CORELENS_UPDATE_TOKEN: ${{ secrets.UPDATE_DOWNLOAD_TOKEN }}',
      'CORELENS_UPDATE_TOKEN: ${{ secrets.UPDATE_DOWNLOAD_TOKEN }}',
      'token: ${{ secrets.UPDATE_DOWNLOAD_TOKEN }}',
      'token: ${{ secrets.UPDATE_DOWNLOAD_TOKEN }}',
    ]);
    expect(uses(check)).toEqual(['token: ${{ secrets.UPDATE_DOWNLOAD_TOKEN }}']);
    for (const other of ['notary-status.yml', 'windows-signing-check.yml']) {
      expect(read(`.github/workflows/${other}`), other).not.toContain('UPDATE_DOWNLOAD_TOKEN');
    }
  });

  it('is proven before each release build, and a release without one stops', () => {
    for (const name of ['bundle', 'bundle-macos']) {
      const j = job(name);
      const proof = j.indexOf('- name: The update pass reads the installers\n');
      const built = j.indexOf('- name: Build bundles\n');
      expect(proof, name).toBeGreaterThan(-1);
      expect(built, name).toBeGreaterThan(proof);
      const s = step(j, 'The update pass reads the installers');
      expect(s).toContain('uses: ./.github/actions/update-pass');
      expect(s).toContain("required: ${{ startsWith(github.ref, 'refs/tags/v') }}");
      expect(step(j, 'Build bundles')).toContain('CORELENS_UPDATE_TOKEN: ${{ secrets.UPDATE_DOWNLOAD_TOKEN }}');
    }
    // Missing where it is required, or refused by the installers' repository: no build.
    expect(action).toMatch(/if \[ "\$REQUIRED" = "true" \]; then\s+echo "::error[^\n]*\n\s+exit 1/);
    expect(action).toMatch(/if \[ "\$status" != "200" \]; then\s+echo "::error[^\n]*\n\s+exit 1/);
    expect(action).toContain(`https://api.github.com/repos/${INSTALLERS}/releases?per_page=1`);
  });

  it('is printed nowhere', () => {
    expect(action).toContain('CORELENS_UPDATE_TOKEN: ${{ inputs.token }}');
    const run = action.slice(action.indexOf('run: |'));
    // Named twice: whether it is there, and in the one header it is sent in.
    const named = run.split('\n').filter((l) => l.includes('$CORELENS_UPDATE_TOKEN'));
    expect(named.map((l) => l.trim())).toEqual([
      'if [ -z "$CORELENS_UPDATE_TOKEN" ]; then',
      '-H "Authorization: Bearer $CORELENS_UPDATE_TOKEN" -H "Accept: application/vnd.github+json" \\',
    ]);
    expect(run).not.toMatch(/\$\{\{/);
    expect(run).not.toMatch(/curl[^\n]*(-v|--verbose|--trace)/);
    expect(run).toContain("-o /dev/null -w '%{http_code}'");
  });

  it('can be tried by hand, by a job that does nothing else', () => {
    const on = check.slice(check.indexOf('\non:'), check.indexOf('\npermissions:'));
    expect(on).toContain('workflow_dispatch');
    expect(on).not.toMatch(/push|pull_request|schedule|release/);
    expect(check).toMatch(/\npermissions:\n {2}contents: read\n/);
    expect(check).toContain("required: 'true'");
    expect(check).toContain('persist-credentials: false');
    expect(check).not.toMatch(/upload-artifact|gh release|tauri|npm (ci|run)/);
  });

  it('is shown by the application to the installers and to no other address', () => {
    const updater = read('src-tauri/src/updater.rs');
    // rustfmt wraps the constant after its `=`: read with whitespace runs as one space.
    expect(updater.replace(/\s+/g, ' ')).toContain(`const INSTALLERS: &str = "https://api.github.com/repos/${INSTALLERS}/releases/assets/";`);
    expect(updater).toContain('option_env!("CORELENS_UPDATE_TOKEN")');
    // For the download alone: the check that asks the update address has no pass.
    expect(updater).toContain('if let Some(shown) = pass_for(&update.download_url, pass()) {');
    expect(updater.match(/pass\(\)/g)?.length).toBe(2);
    expect(updater).toContain('shown.set_sensitive(true);');
    // Nothing that writes a line writes the pass.
    for (const line of updater.split('\n').filter((l) => /applog|println!|eprintln!|log::/.test(l))) {
      expect(line).not.toMatch(/pass|CORELENS_UPDATE_TOKEN|headers/);
    }
  });

  it('is good for the place the release puts the installers', () => {
    const publish = read('scripts/publish-update.sh');
    expect(publish).toContain(`installers="${INSTALLERS}"`);
    expect(publish).toContain('sha256sum --check --ignore-missing SHA256SUMS.txt');
    // The script holds no pass: the one a copy shows is in the build.
    expect(publish).not.toMatch(/UPDATE_DOWNLOAD_TOKEN|CORELENS_UPDATE_TOKEN/);
  });

  it('keeps the version before at the address in the same commit as the new one', () => {
    const publish = read('scripts/publish-update.sh');
    // One program decides which file goes where, and is told --older as the script was.
    const put = 'node "$here/scripts/update-manifest.mjs" --put "$updates/corelens-desktop-ai" "$work/published.json" ${older:+"$older"}';
    expect(publish).toContain(put);
    // The file and the folder of what came before are added after it and
    // before the one commit and the one push.
    const at = (text: string) => publish.indexOf(text);
    const order = [put, 'add corelens-desktop-ai/latest.json', 'add corelens-desktop-ai/before\n', 'commit --quiet -m "Corelens Desktop AI $version"', 'push --quiet origin main'].map(at);
    expect(order.every((n) => n > -1)).toBe(true);
    expect([...order].sort((a, b) => a - b)).toEqual(order);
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
