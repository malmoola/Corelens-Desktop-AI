import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

/**
 * Cargo.lock lists two old D-Bus crates that advisories are open against and
 * that have no fixed release. `.cargo/audit.toml` ignores those advisories on
 * one ground: the crates are never compiled. This asks cargo whether that is
 * still so, for every platform and with every feature on.
 */
const root = fileURLToPath(new URL('..', import.meta.url));
const cargo = (...args) => spawnSync('cargo', args, { cwd: root, encoding: 'utf8', timeout: 110_000 });
const hasCargo = cargo('--version').status === 0;

describe.skipIf(!hasCargo)('the old D-Bus crates in the lock file', () => {
  const lock = readFileSync(join(root, 'Cargo.lock'), 'utf8').replace(/\r\n/g, '\n');
  for (const [name, version] of [['zbus', '4.4.0'], ['zvariant', '4.2.0']]) {
    it.skipIf(!lock.includes(`name = "${name}"\nversion = "${version}"`))(`${name} ${version} is never compiled`, () => {
      const r = cargo('tree', '--locked', '--workspace', '--all-features', '--target', 'all', '-i', `${name}@${version}`);
      expect(r.status, r.stderr).toBe(0);
      expect(r.stdout.trim()).toBe('');
    }, 120_000);
  }

  it('the zbus that is compiled is a patched one', () => {
    const versions = [...lock.matchAll(/name = "zbus"\nversion = "(5\.\d+\.\d+)"/g)].map((m) => m[1].split('.').map(Number));
    expect(versions).toHaveLength(1);
    const [, minor, patch] = versions[0];
    expect(minor > 19 || (minor === 19 && patch >= 3)).toBe(true);
  });
});
