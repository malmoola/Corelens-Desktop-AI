/* eslint-env node */
/**
 * scripts/fmt-at-merge.sh, run on a small repository of its own: a main, and
 * a branch shaped like the rustfmt one (the rustfmt.toml commit, the
 * formatting commit, then a source fix and the blame file). cargo is a stand-in
 * that "formats" a Rust file by adding a line to it.
 */
import { execFileSync, spawnSync } from 'node:child_process';
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterEach, describe, expect, it } from 'vitest';

const script = fileURLToPath(new URL('./fmt-at-merge.sh', import.meta.url));

const env = {
  ...process.env,
  GIT_AUTHOR_NAME: 'test',
  GIT_AUTHOR_EMAIL: 'test@example.com',
  GIT_COMMITTER_NAME: 'test',
  GIT_COMMITTER_EMAIL: 'test@example.com',
  GIT_CONFIG_NOSYSTEM: '1',
  GIT_CONFIG_GLOBAL: '/dev/null',
};

const temps = [];
afterEach(() => {
  for (const d of temps.splice(0)) rmSync(d, { recursive: true, force: true });
});

/** A repository with main and style/rustfmt; returns its path and helpers. */
function repository() {
  const dir = mkdtempSync(join(tmpdir(), 'fmt-at-merge-test-'));
  temps.push(dir);
  const repo = join(dir, 'repo');
  const cargo = join(dir, 'cargo');
  writeFileSync(
    cargo,
    [
      '#!/usr/bin/env bash',
      'set -e',
      'mark="// formatted"',
      'for f in $(git ls-files "*.rs"); do',
      '  if ! grep -qx "$mark" "$f"; then',
      '    [ "$3" = "--check" ] && exit 1',
      '    echo "$mark" >> "$f"',
      '  fi',
      'done',
      '',
    ].join('\n'),
  );
  chmodSync(cargo, 0o755);
  const git = (...args) => execFileSync('git', args, { cwd: repo, env, encoding: 'utf8' }).trim();
  const write = (name, body) => writeFileSync(join(repo, name), body);
  const commit = (subject) => {
    git('add', '-A');
    git('commit', '-q', '-m', subject);
    return git('rev-parse', 'HEAD');
  };
  execFileSync('git', ['init', '-q', '-b', 'main', repo], { env });
  write('a.rs', 'fn a() {}\n');
  write('b.rs', 'fn b() {\n    one();\n}\n');
  commit('Start');
  git('checkout', '-q', '-b', 'style/rustfmt');
  write('rustfmt.toml', '');
  commit("Add rustfmt.toml with rustfmt's defaults");
  execFileSync(cargo, ['fmt', '--all'], { cwd: repo, env });
  const fmt = commit("Format the Rust code with rustfmt's defaults");
  write('b.rs', readFileSync(join(repo, 'b.rs'), 'utf8').replace('one()', 'two()'));
  commit('Fix a test that reads the source');
  write('.git-blame-ignore-revs', `# formatting\n${fmt}\n`);
  commit('Keep the formatting commit out of git blame');
  const tip = git('rev-parse', 'HEAD');
  git('checkout', '-q', 'main');
  const run = () =>
    spawnSync('bash', [script, 'style/rustfmt', 'main'], {
      cwd: repo,
      env: { ...env, CARGO: cargo },
      encoding: 'utf8',
    });
  return { repo, git, write, commit, run, fmt, tip };
}

// fmt-at-merge.sh is a bash script run on the Linux machine that merges the
// formatting; it never runs on Windows, and its stand-in cargo is a bash
// script Windows cannot start. The same rule as bench-gate's process tests.
describe.skipIf(process.platform === 'win32')('scripts/fmt-at-merge.sh', () => {
  it('rebuilds the branch on main and names the new formatting commit for git blame', () => {
    const r = repository();
    r.write('c.rs', 'fn c() {}\n');
    r.commit('Main moves on');
    const out = r.run();
    expect(out.status, out.stderr).toBe(0);
    const fmt = r.git('log', '-1', '--format=%H', "--grep=Format the Rust code", 'style/rustfmt');
    expect(fmt).not.toBe(r.fmt);
    expect(r.git('show', 'style/rustfmt:.git-blame-ignore-revs')).toContain(fmt);
    expect(r.git('show', 'style/rustfmt:c.rs')).toContain('// formatted');
    expect(r.git('rev-parse', 'style/rustfmt-before-refmt')).toBe(r.tip);
  });

  it('says the branch must be merged with a merge commit, or git blame ignores nothing', () => {
    const r = repository();
    const out = r.run();
    expect(out.status, out.stderr).toBe(0);
    expect(out.stdout).toMatch(/merge commit/);
    expect(out.stdout).toMatch(/not .*squash.*rebase|squash.*rebase/i);
    const readme = readFileSync(fileURLToPath(new URL('../README.md', import.meta.url)), 'utf8');
    const section = readme.slice(readme.indexOf('.git-blame-ignore-revs') - 400, readme.indexOf('.git-blame-ignore-revs') + 800);
    expect(section).toMatch(/merge commit/);
  });

  it('does not overwrite the kept branch when run again after a stopped run', () => {
    const r = repository();
    // main changes the line the branch's source fix changes: that cherry-pick stops.
    r.write('b.rs', 'fn b() {\n    three();\n}\n');
    r.commit('Main changes the same line');
    const first = r.run();
    expect(first.status).not.toBe(0);
    expect(r.git('rev-parse', 'style/rustfmt-before-refmt')).toBe(r.tip);
    r.git('cherry-pick', '--abort');

    const again = r.run();
    expect(again.status).not.toBe(0);
    expect(again.stderr).toMatch(/style\/rustfmt-before-refmt/);
    expect(r.git('rev-parse', 'style/rustfmt-before-refmt')).toBe(r.tip);
  });

  it('refuses a branch with nothing after its formatting commit', () => {
    const r = repository();
    r.git('branch', '-f', 'style/rustfmt', r.fmt);
    const out = r.run();
    expect(out.status).not.toBe(0);
    expect(out.stderr).toMatch(/nothing after/);
    expect(r.git('branch', '--list', 'style/rustfmt-before-refmt')).toBe('');
    expect(r.git('rev-parse', 'style/rustfmt')).toBe(r.fmt);
  });
});
