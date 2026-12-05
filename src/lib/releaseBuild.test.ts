import { execFileSync } from 'child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'fs';
import { tmpdir } from 'os';
import { join } from 'path';
import { fileURLToPath } from 'url';
import { afterEach, describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

/**
 * What a shipped build leaves out. The installer carries the page and the
 * program and nothing that rebuilds the source from them: no source maps, no
 * hook the harnesses reach the store through, no symbols, and no path of the
 * machine it was built on.
 */
const root = fileURLToPath(new URL('../..', import.meta.url));
const read = (p: string) => readText(join(root, p));
const script = join(root, 'scripts/check-release-bundle.mjs');

const dirs: string[] = [];
afterEach(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

/** A built page in a folder of its own, with the files given. */
function built(files: Record<string, string>): string {
  const dir = mkdtempSync(join(tmpdir(), 'cv-dist-'));
  dirs.push(dir);
  for (const [name, text] of Object.entries(files)) {
    mkdirSync(join(dir, name, '..'), { recursive: true });
    writeFileSync(join(dir, name), text);
  }
  return dir;
}

/** The check's exit and what it said. */
function check(dir: string): { ok: boolean; said: string } {
  try {
    const out = execFileSync(process.execPath, [script, dir], { encoding: 'utf8', stdio: 'pipe' });
    return { ok: true, said: out };
  } catch (e) {
    const err = e as { stdout?: string; stderr?: string };
    return { ok: false, said: `${err.stdout ?? ''}${err.stderr ?? ''}` };
  }
}

const clean = {
  'index.html': '<!doctype html><script type="module" src="/assets/index-abc.js"></script>',
  'assets/index-abc.js': 'const a=1;export{a};',
  'assets/index-abc.css': '.a{color:red}',
};

describe('the check on a built page', () => {
  it('passes a page with nothing left in it', () => {
    const r = check(built(clean));
    expect(r.ok, r.said).toBe(true);
  });

  it('refuses a source map beside the page', () => {
    const r = check(built({ ...clean, 'assets/index-abc.js.map': '{"version":3}' }));
    expect(r.ok).toBe(false);
    expect(r.said).toContain('index-abc.js.map');
  });

  it('refuses a script that points at a source map or carries one inline', () => {
    expect(check(built({ ...clean, 'assets/index-abc.js': 'x();\n//# sourceMappingURL=index-abc.js.map' })).ok).toBe(false);
    expect(check(built({ ...clean, 'assets/index-abc.css': '.a{}/*# sourceMappingURL=data:application/json;base64,e30= */' })).ok).toBe(false);
  });

  it("refuses the harnesses' hook into the store", () => {
    const r = check(built({ ...clean, 'assets/index-abc.js': 'window.__cvStore=s;' }));
    expect(r.ok).toBe(false);
    expect(r.said).toContain('__cvStore');
  });

  it('refuses a path of the machine it was built on', () => {
    for (const p of ['/home/runner/work/x/src/App.tsx', '/Users/runner/work/x/src/App.tsx', 'C:\\Users\\runneradmin\\x\\src\\App.tsx', 'D:\\a\\x\\src\\App.tsx']) {
      expect(check(built({ ...clean, 'assets/index-abc.js': `throw new Error("${p.replace(/\\/g, '\\\\')}")` })).ok, p).toBe(false);
    }
  });

  it('refuses an empty folder, so a build that wrote nowhere does not pass', () => {
    expect(check(built({})).ok).toBe(false);
  });
});

describe('what the builds are told', () => {
  it('runs the check on every build of the page, the installers\' included', () => {
    const pkg = JSON.parse(read('package.json'));
    expect(pkg.scripts.build).toMatch(/vite build && node scripts\/check-release-bundle\.mjs dist$/);
    expect(JSON.parse(read('src-tauri/tauri.conf.json')).build.beforeBuildCommand).toBe('npm run build');
  });

  it('writes no source map', () => {
    expect(read('vite.config.ts')).toMatch(/sourcemap:\s*false/);
  });

  // Line tables are built only to be split into a symbol file of their own
  // (a PDB, a dSYM, a .dwp) that stays on the build machine; the program
  // that ships is stripped of everything, and full debug information is
  // never built.
  it('strips the program and ships it without debug information', () => {
    const release = read('Cargo.toml').split('[profile.release]')[1]?.split(/^\[/m)[0] ?? '';
    expect(release).toMatch(/^strip = true$/m);
    const debug = release.match(/^debug = (.*)$/m)?.[1];
    expect(['false', '"line-tables-only"']).toContain(debug);
    if (debug !== 'false') expect(release).toMatch(/^split-debuginfo = "packed"$/m);
  });

  // Cargo splits RUSTFLAGS on whitespace, so a user folder such as
  // C:\Users\Jane Doe would cut a remap in two and stop the build. The
  // local Windows build hands the flags over one by one instead, keeping
  // any the person had set.
  it('hands the Windows build its path remaps whole, so a folder with a space stays one flag', () => {
    const ps1 = read('scripts/build-windows-local.ps1');
    expect(ps1).not.toMatch(/^\s*\$env:RUSTFLAGS\s*=/m);
    expect(ps1).toMatch(/\$env:CARGO_ENCODED_RUSTFLAGS\s*=\s*\(.*\$remap.*\)\s*-join\s*\$sep/);
    expect(ps1).toMatch(/\$sep\s*=\s*\[char\]0x1f/);
  });

  it('ships no developer tools in the window', () => {
    const tauri = read('src-tauri/Cargo.toml').match(/^tauri = .*$/m)?.[0] ?? '';
    expect(tauri).not.toContain('devtools');
  });
});
