/**
 * The check that a build holds no secret: each kind is found, as UTF-8 and
 * as UTF-16LE, what was found is never printed, and a build without one
 * passes.
 *
 * Nothing here is a credential, and nothing in this file is shaped like
 * one: each sample is put together when the test runs, from pieces that
 * are not.
 */
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';

import { SHORTEST_VALUE, check, filesUnder, findSecrets, namedValues } from './no-secrets-in-build.mjs';

const fake = (n) => 'FAKE'.repeat(Math.ceil(n / 4)).slice(0, n);
const dashes = '-'.repeat(5);
const comment = ['untrusted', 'comment:'].join(' ');

/** One sample of each kind, by the name a finding gives it. */
const samples = [
  ['GitHub token', ['github', 'pat', fake(22), fake(59)].join('_')],
  ['GitHub token', `${'gh'}p_${fake(36)}`],
  ['GitHub token', `${'gh'}s_${fake(40)}`],
  ['private key (PEM)', `${dashes}BEGIN PRIVATE KEY${dashes}\n${fake(64)}\n${dashes}END PRIVATE KEY${dashes}`],
  ['private key (PEM)', `${dashes}BEGIN OPENSSH PRIVATE KEY${dashes}\r\n${fake(70)}`],
  ['private key (PEM)', `${dashes}BEGIN RSA PRIVATE KEY${dashes}\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,${fake(32)}\n\n${fake(64)}`],
  // As a key is written inside JSON.
  ['private key (PEM)', `${dashes}BEGIN EC PRIVATE KEY${dashes}\\n${fake(64)}`],
  ['minisign secret key', `${comment} minisign encrypted secret key\n${fake(100)}`],
  ['minisign secret key', `${comment} rsign encrypted secret key\n${fake(100)}`],
  ['minisign secret key (base64)', Buffer.from(`${comment} rsign encrypted secret key\n${fake(212)}\n`).toString('base64')],
  ['AWS access key id', `${'AK'}IA${fake(16)}`],
  ['Anthropic key', `${'sk'}-ant-${fake(8)}-${fake(40)}`],
  ['OpenAI key', `${'sk'}-proj-${fake(48)}`],
  ['OpenAI key', `${'sk'}-${fake(48)}`],
  ['Slack token', `${'xox'}b-${'1'.repeat(12)}-${fake(24)}`],
];

/** A sample inside what a program looks like: bytes either side of it. */
const within = (text, encoding = 'utf8') => Buffer.concat([Buffer.from([0, 1, 2, 0xff, 0xfe, 0, 0x7f]), Buffer.from(text, encoding), Buffer.from([0, 0, 0xc3, 0x28, 9])]);

describe('the check that a build holds no secret', () => {
  const made = [];
  const folder = () => {
    const dir = mkdtempSync(join(tmpdir(), 'no-secrets-'));
    made.push(dir);
    return dir;
  };
  afterEach(() => {
    for (const dir of made.splice(0)) rmSync(dir, { recursive: true, force: true });
  });

  for (const [kind, sample] of samples) {
    it(`finds a ${kind} (${sample.length} characters), as UTF-8 and as UTF-16LE`, () => {
      const narrow = findSecrets(within(sample));
      expect(narrow.map((f) => f.kind)).toContain(kind);
      expect(narrow.find((f) => f.kind === kind)).toMatchObject({ offset: 7, encoding: 'UTF-8' });
      const wide = findSecrets(within(sample, 'utf16le'));
      expect(wide.find((f) => f.kind === kind)).toMatchObject({ offset: 7, encoding: 'UTF-16LE' });
      // From an even byte as well as from an odd one.
      const even = findSecrets(Buffer.concat([Buffer.from([0]), within(sample, 'utf16le')]));
      expect(even.find((f) => f.kind === kind)).toMatchObject({ offset: 8, encoding: 'UTF-16LE' });
    });
  }

  it('finds the value of each variable it is told of, and names the variable alone', () => {
    const password = ['not', 'a', 'real', 'password', fake(6)].join('+');
    const env = { NO_SECRETS_VALUES: 'FIXTURE_PASSWORD, FIXTURE_OTHER', FIXTURE_PASSWORD: `${password}\n`, FIXTURE_OTHER: fake(12) };
    const { values, notes } = namedValues(env.NO_SECRETS_VALUES, env);
    expect(notes).toEqual([]);
    expect(values.map((v) => v.name)).toEqual(['FIXTURE_PASSWORD', 'FIXTURE_OTHER']);
    expect(findSecrets(within(password), values)).toEqual([{ kind: 'the value of FIXTURE_PASSWORD', offset: 7, encoding: 'UTF-8' }]);
    expect(findSecrets(within(password, 'utf16le'), values)).toEqual([{ kind: 'the value of FIXTURE_PASSWORD', offset: 7, encoding: 'UTF-16LE' }]);
    // Each place it is at.
    expect(findSecrets(Buffer.concat([within(password), within(password)]), values).map((f) => f.offset)).toEqual([7, 7 + within(password).length]);
    expect(findSecrets(within('nothing of the kind'), values)).toEqual([]);
  });

  it('does not search for a value shorter than eight characters, and says so', () => {
    expect(SHORTEST_VALUE).toBe(8);
    const env = { NO_SECRETS_VALUES: 'FIXTURE_SHORT,FIXTURE_UNSET,FIXTURE_EMPTY,FIXTURE_LONG', FIXTURE_SHORT: 'seven77', FIXTURE_EMPTY: '  ', FIXTURE_LONG: 'eight888' };
    const { values, notes } = namedValues(env.NO_SECRETS_VALUES, env);
    expect(values).toEqual([{ name: 'FIXTURE_LONG', value: 'eight888' }]);
    expect(notes).toEqual(['FIXTURE_SHORT: shorter than 8 characters, so not searched for', 'FIXTURE_UNSET: not set, so not searched for', 'FIXTURE_EMPTY: not set, so not searched for']);
    const dir = folder();
    writeFileSync(join(dir, 'app.bin'), within('seven77 and nothing else'));
    const { code, lines } = check([dir], env);
    expect(code).toBe(0);
    expect(lines).toContain('FIXTURE_SHORT: shorter than 8 characters, so not searched for');
    expect(lines.join('\n')).not.toContain('seven77');
    expect(namedValues(undefined, {})).toEqual({ values: [], notes: [] });
  });

  it('passes a build that holds none', () => {
    const dir = folder();
    // What a program that reads keys and talks to these services holds:
    // the header a key file begins with and no key, a signature's comment,
    // a public key, the beginnings of names, a placeholder.
    const harmless = [
      `${dashes}BEGIN OPENSSH PRIVATE KEY${dashes}`,
      `${dashes}BEGIN PRIVATE KEY${dashes}${dashes}END PRIVATE KEY${dashes}`,
      `${dashes}BEGIN CERTIFICATE${dashes}\n${fake(64)}`,
      `${dashes}BEGIN PUBLIC KEY${dashes}\n${fake(64)}`,
      `${comment} signature from tauri secret key\n${fake(100)}`,
      Buffer.from(`${comment} signature from tauri secret key\n${fake(100)}\n`).toString('base64'),
      `${comment} minisign public key: ${fake(16)}\n${fake(56)}`,
      Buffer.from(`${comment} minisign public key: ${fake(16)}\n${fake(56)}\n`).toString('base64'),
      `${'sk'}-ant-...`,
      `${'gh'}p_`,
      `github${'_pat_'}`,
      `task-${fake(48)}`,
      `${'AK'}IA`,
      fake(4000),
    ];
    writeFileSync(join(dir, 'app.bin'), Buffer.concat(harmless.map((h) => within(h))));
    writeFileSync(join(dir, 'wide.bin'), Buffer.concat(harmless.map((h) => within(h, 'utf16le'))));
    const { code, lines } = check([dir], {});
    expect(lines.filter((l) => l.startsWith('::error'))).toEqual([]);
    expect(code).toBe(0);
    expect(lines.at(-1)).toMatch(/^No secret in the build: 2 files, \d+ bytes searched\.$/);
  });

  it('walks a folder, names the file, the kind and the byte, and never what it found', () => {
    const dir = folder();
    mkdirSync(join(dir, 'inner', 'deeper'), { recursive: true });
    const token = samples[0][1];
    const password = ['not', 'a', 'real', 'password', fake(6)].join('+');
    writeFileSync(join(dir, 'clean.bin'), within('nothing here'));
    writeFileSync(join(dir, 'inner', 'deeper', 'app.bin'), Buffer.concat([within('x'.repeat(100)), within(token), within(password, 'utf16le')]));
    expect(filesUnder([dir])).toEqual([join(dir, 'clean.bin'), join(dir, 'inner', 'deeper', 'app.bin')]);
    const env = { NO_SECRETS_VALUES: 'FIXTURE_PASSWORD', FIXTURE_PASSWORD: password };
    const { code, lines } = check([dir], env);
    expect(code).toBe(1);
    const file = join(dir, 'inner', 'deeper', 'app.bin');
    expect(lines.filter((l) => l.startsWith('::error'))).toEqual([
      `::error title=Secrets in the build::${file}: GitHub token at byte ${within('x'.repeat(100)).length + 7} (UTF-8)`,
      `::error title=Secrets in the build::${file}: the value of FIXTURE_PASSWORD at byte ${within('x'.repeat(100)).length + within(token).length + 7} (UTF-16LE)`,
    ]);
    const said = lines.join('\n');
    for (const never of [token, token.slice(0, 20), token.slice(-12), password, fake(12)]) expect(said).not.toContain(never);

    // The same as the program a build runs: the exit code, and the output.
    const program = fileURLToPath(new URL('./no-secrets-in-build.mjs', import.meta.url));
    let failed = null;
    try {
      execFileSync(process.execPath, [program, dir], { encoding: 'utf8', env: { PATH: process.env.PATH, ...env }, stdio: ['ignore', 'pipe', 'pipe'] });
    } catch (e) {
      failed = e;
    }
    expect(failed?.status).toBe(1);
    const printed = `${failed?.stdout}${failed?.stderr}`;
    expect(printed).toContain('::error title=Secrets in the build::');
    expect(printed).toContain('the value of FIXTURE_PASSWORD at byte');
    for (const never of [token, token.slice(0, 20), password, fake(12)]) expect(printed).not.toContain(never);
    const clean = execFileSync(process.execPath, [program, join(dir, 'clean.bin')], { encoding: 'utf8', env: { PATH: process.env.PATH } });
    expect(clean).toMatch(/^No secret in the build: 1 file, \d+ bytes searched\.\n$/);
  });

  it('fails when there is nothing to search: a build that is not where it was looked for is not a clean one', () => {
    const dir = folder();
    expect(check([], {}).code).toBe(2);
    expect(check([dir], {}).code).toBe(2);
    const missing = check([join(dir, 'not-built')], {});
    expect(missing.code).toBe(2);
    expect(missing.lines.at(-1)).toContain('nothing to search at');
  });

  it('finds one that lies across the join of two pieces of a large file', () => {
    const token = samples[0][1];
    const piece = 32 * 1024 * 1024;
    for (const before of [piece - 20, piece - 16 * 1024 - 5]) {
      const bytes = Buffer.concat([Buffer.alloc(before, 0x2e), Buffer.from(token), Buffer.alloc(64, 0x2e)]);
      expect(findSecrets(bytes)).toEqual([{ kind: 'GitHub token', offset: before, encoding: 'UTF-8' }]);
    }
  });
});
