import { execFileSync } from 'child_process';
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'fs';
import { tmpdir } from 'os';
import { join } from 'path';
import { fileURLToPath } from 'url';
import { afterEach, describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

/**
 * scripts/symbolise.sh hands llvm-symbolizer something it can open, at the
 * address the symbols use, and says so when it cannot resolve anything. A
 * stand-in llvm-symbolizer on the PATH writes down what it was given.
 */
const script = fileURLToPath(new URL('../../scripts/symbolise.sh', import.meta.url));

const dirs: string[] = [];
afterEach(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

function folder(): string {
  const d = mkdtempSync(join(tmpdir(), 'cv-sym-'));
  dirs.push(d);
  return d;
}

/** A stand-in llvm-symbolizer that records its arguments, then answers or fails. */
function symbolizer(fail: boolean): { bin: string; args: () => string[] } {
  const bin = folder();
  const log = join(bin, 'args');
  const body = fail
    ? `printf '%s\\n' "$@" > '${log}'; echo "llvm-symbolizer: error: 'x.pdb': PDB does not support the Binary interface" >&2; exit 1`
    : `printf '%s\\n' "$@" > '${log}'; for a in "$@"; do case "$a" in 0x*) printf '%s\\nmain\\nsrc/main.rs:294:5\\n\\n' "$a";; esac; done`;
  writeFileSync(join(bin, 'llvm-symbolizer'), `#!/usr/bin/env bash\n${body}\n`);
  chmodSync(join(bin, 'llvm-symbolizer'), 0o755);
  return { bin, args: () => readText(log).trim().split('\n') };
}

function run(bin: string, report: string, syms: string): { ok: boolean; out: string; err: string } {
  try {
    const out = execFileSync('bash', [script, report, syms], { encoding: 'utf8', stdio: 'pipe', env: { ...process.env, PATH: `${bin}:${process.env.PATH ?? ''}` } });
    return { ok: true, out, err: '' };
  } catch (e) {
    const x = e as { stdout?: string; stderr?: string };
    return { ok: false, out: x.stdout ?? '', err: x.stderr ?? '' };
  }
}

function report(dir: string, module: string): string {
  const p = join(dir, 'report.txt');
  writeFileSync(p, `#00 libsystem.dylib+0x10\n#03 ${module}+0x1a2b2c\n`);
  return p;
}

describe.skipIf(process.platform === 'win32')('symbolise.sh', () => {
  it('says why when llvm-symbolizer fails, rather than printing nothing', () => {
    const s = symbolizer(true);
    const d = folder();
    writeFileSync(join(d, 'corelens_desktop_ai.pdb'), 'pdb');
    writeFileSync(join(d, 'corelens-desktop-ai.exe'), 'exe');
    const r = run(s.bin, report(d, 'corelens-desktop-ai.exe'), join(d, 'corelens_desktop_ai.pdb'));
    expect(r.ok).toBe(false);
    expect(r.err).toContain('PDB does not support the Binary interface');
  });

  it('opens a PDB through the executable kept beside it, and says so when there is none', () => {
    const s = symbolizer(false);
    const d = folder();
    writeFileSync(join(d, 'corelens_desktop_ai.pdb'), 'pdb');
    const missing = run(s.bin, report(d, 'corelens-desktop-ai.exe'), join(d, 'corelens_desktop_ai.pdb'));
    expect(missing.ok).toBe(false);
    expect(missing.err).toContain('corelens-desktop-ai.exe');
    writeFileSync(join(d, 'corelens-desktop-ai.exe'), 'exe');
    const r = run(s.bin, report(d, 'corelens-desktop-ai.exe'), join(d, 'corelens_desktop_ai.pdb'));
    expect(r.ok, r.err).toBe(true);
    expect(s.args()).toContain(`--obj=${join(d, 'corelens-desktop-ai.exe')}`);
    expect(s.args()).toContain('--relative-address');
    expect(r.out).toContain('#03 0x1a2b2c');
  });

  it('opens a dSYM through the DWARF file inside it, at the address the image is linked at', () => {
    const s = symbolizer(false);
    const d = folder();
    const dsym = join(d, 'corelens-desktop-ai.dSYM');
    mkdirSync(join(dsym, 'Contents/Resources/DWARF'), { recursive: true });
    writeFileSync(join(dsym, 'Contents/Resources/DWARF/corelens-desktop-ai'), 'dwarf');
    const r = run(s.bin, report(d, 'corelens-desktop-ai'), dsym);
    expect(r.ok, r.err).toBe(true);
    const args = s.args();
    expect(args).toContain(`--obj=${join(dsym, 'Contents/Resources/DWARF/corelens-desktop-ai')}`);
    expect(args).not.toContain('--relative-address');
    // The report's offset from the image's load address, on the image's
    // own __TEXT base.
    expect(args).toContain('0x1001a2b2c');
    expect(r.out).toContain('#03 0x1001a2b2c');
    expect(r.out).toContain('src/main.rs:294:5');
  });
});
