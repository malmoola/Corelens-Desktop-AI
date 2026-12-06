/* eslint-env node */
/**
 * The canvas speed gate's own plumbing: it measures the builds it was asked
 * to measure, and its verdict counts only what was measured in full. The
 * bench itself needs a browser and a quiet machine and is not run here; the
 * run files below are written by hand in the shape bench-canvas.mjs writes.
 */
import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { createServer as createHttpServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterEach, describe, expect, it } from 'vitest';

const root = fileURLToPath(new URL('..', import.meta.url));

/** Runs a command to its end without blocking this process, so a server it
 *  talks to here can still answer. One that has not ended after `timeoutMs`
 *  is killed and the test fails saying so: a guard against a hang only, set
 *  inside the tests' own time limit so that this message is the one seen. */
function run(cmd, args, env, timeoutMs = 60_000) {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, { cwd: root, env: { ...process.env, ...env } });
    let out = '';
    let killed = false;
    child.stdout.on('data', (d) => { out += d; });
    child.stderr.on('data', (d) => { out += d; });
    const timer = setTimeout(() => { killed = true; child.kill('SIGKILL'); }, timeoutMs);
    child.on('close', (code) => {
      clearTimeout(timer);
      if (killed) reject(new Error(`${cmd} ${args.join(' ')} had not ended after ${timeoutMs / 1000} s and was killed; it had said:\n${out}`));
      else resolve({ code, out });
    });
  });
}

// Each test starts Node or a shell script as a process of its own: well
// under a second on a quiet machine, several on a busy one, past the
// default five. The limit is a guard against a hang only.
const RUNS_A_PROCESS = { timeout: 90_000 };

const temps = [];
const tempDir = () => {
  const d = mkdtempSync(join(tmpdir(), 'bench-gate-test-'));
  temps.push(d);
  return d;
};
afterEach(() => {
  for (const d of temps.splice(0)) rmSync(d, { recursive: true, force: true });
});

/** One run as bench-canvas.mjs records it, with every frame figure `ms`. */
function benchRun(n, ms = 20) {
  const gesture = (extra) => ({ meanMs: ms, p95Ms: 33.3, maxMs: 50, over50Pct: 0, busyMs: 100, frames: 150, steps: 150, styleWrites: 150, ...extra });
  return {
    run: n, size: 500, links: 2000, linkSum: 4242, linkSumKnown: true, engine: 'chromium',
    open: { wallMs: 1500, countsMs: 1200, full: true, drawnNodes: 500, wantNodes: 500, drawnEdges: 2000, wantEdges: 2000, old: { wallMs: 1400 } },
    monitoring: null,
    scenarios: {
      idle: { meanMs: 16.7, p95Ms: 16.7, maxMs: 16.7, frames: 120, steps: 0 },
      pan: gesture({ firstMs: 33.3, worstAfterFirstMs: 50 }),
      zoom: gesture({ firstMs: 33.3, worstAfterFirstMs: 50 }),
      drag: gesture({ pressMs: 50, releaseMs: 33.3 }),
    },
  };
}

function writeRun(dir, row, side, i, { ms = 20, steps = 150, empty = false } = {}) {
  const config = { row: row.replace(/steps\d+$/, ''), links: 2000, pathType: 'smoothstep', labels: false, art: false, monitor: false, zoom: 'fit', drag2: null, steps, runs: 1, browser: 'chromium', check: false, monitorRate: 60 };
  const results = empty ? [] : [{ size: 500, runs: [benchRun(1, ms)], median: null, check: null }];
  writeFileSync(join(dir, `${row}-${side}-${i}.json`), JSON.stringify({ at: '2026-01-01T00:00:00Z', url: 'http://127.0.0.1:1/', engine: 'chromium', config, sizes: [500], results }));
}

const verdict = (dir, env = {}) => run('node', ['e2e/bench-verdict.mjs', dir], env);

describe('the verdict', RUNS_A_PROCESS, () => {
  it('passes a full set of runs that match', async () => {
    const dir = tempDir();
    writeFileSync(join(dir, 'plan.json'), JSON.stringify({ rows: ['G1', 'G2'], runs: 2 }));
    for (const row of ['G1', 'G2']) for (const side of ['base', 'head']) for (const i of [1, 2]) writeRun(dir, row, side, i);
    const { code, out } = await verdict(dir);
    expect(out).toMatch(/VERDICT: no line worse than base/);
    expect(out).not.toMatch(/NOT COMPARABLE/);
    expect(code).toBe(0);
  });

  it('cannot compare a row with runs that did not finish, nor pass a row that never ran', async () => {
    const dir = tempDir();
    writeFileSync(join(dir, 'plan.json'), JSON.stringify({ rows: ['G1', 'G2'], runs: 3 }));
    for (const i of [1, 2, 3]) writeRun(dir, 'G1', 'base', i);
    writeRun(dir, 'G1', 'head', 1);
    // How Node ends when a run throws.
    writeFileSync(join(dir, 'G1-head-2.log'), [
      'node:internal/modules/run_main:123', '    triggerUncaughtException(', '    ^', '',
      'page.mouse.move: Target crashed', '    at measure (e2e/bench-lib.mjs:1:1) {', "  name: 'Error'", '}', '', 'Node.js v22.0.0', '',
    ].join('\n'));
    const { code, out } = await verdict(dir);
    const g1 = out.slice(out.indexOf('G1:'), out.indexOf('G2:'));
    expect(g1).toMatch(/NOT COMPARABLE/);
    expect(g1).toMatch(/head run 2: did not finish.*Target crashed/);
    expect(g1).toMatch(/head run 3: did not finish/);
    expect(out.slice(out.indexOf('G2:'))).toMatch(/NOT COMPARABLE[\s\S]*no run finished on either side/);
    expect(out).toMatch(/VERDICT: 2 row\(s\) cannot be compared/);
    expect(out).not.toMatch(/VERDICT: no line worse than base/);
    expect(code).toBe(1);
  });

  it('without the gate\'s plan, expects every row it finds to have as many runs as the most any has', async () => {
    const dir = tempDir();
    for (const side of ['base', 'head']) for (const i of [1, 2, 3]) writeRun(dir, 'G1', side, i);
    for (const i of [1, 2, 3]) writeRun(dir, 'G2', 'base', i);
    writeRun(dir, 'G2', 'head', 1);
    writeRun(dir, 'G2', 'head', 3, { empty: true });
    const { code, out } = await verdict(dir);
    const g2 = out.slice(out.indexOf('G2:'));
    expect(g2).toMatch(/head run 2: did not finish/);
    expect(g2).toMatch(/head run 3: did not finish/);
    expect(out).toMatch(/VERDICT: 1 row\(s\) cannot be compared/);
    expect(code).toBe(1);
  });

  it('reports an information row beside the gated ones without gating on it', async () => {
    const dir = tempDir();
    writeFileSync(join(dir, 'plan.json'), JSON.stringify({ rows: ['G1'], runs: 1, information: [{ name: 'G1steps60', row: 'G1', steps: 60, runs: 2 }] }));
    writeRun(dir, 'G1', 'base', 1);
    writeRun(dir, 'G1', 'head', 1);
    writeRun(dir, 'G1steps60', 'base', 1, { steps: 60 });
    writeRun(dir, 'G1steps60', 'head', 1, { steps: 60, ms: 40 });
    const { code, out } = await verdict(dir);
    const info = out.slice(out.indexOf('G1steps60'));
    expect(info).toMatch(/information, not gated/);
    expect(info).toMatch(/drag mean.*WORSE/);
    expect(info).toMatch(/base run 2: did not finish/);
    expect(out).toMatch(/VERDICT: no line worse than base/);
    expect(code).toBe(0);
  });
});

/** A port nothing is listening on, as far as anyone can tell. */
const freePort = () => new Promise((resolve) => {
  const s = createServer();
  s.listen(0, '127.0.0.1', () => { const { port } = s.address(); s.close(() => resolve(port)); });
});

describe.skipIf(process.platform === 'win32')('the gate\'s servers', RUNS_A_PROCESS, () => {
  it('refuses a port another server already answers on, rather than measuring that server', async () => {
    const other = createHttpServer((_, res) => res.end('<!doctype html><title>some other build</title>'));
    await new Promise((r) => other.listen(0, '127.0.0.1', r));
    try {
      const cache = tempDir();
      const head = (await run('git', ['rev-parse', 'HEAD'], {})).out.trim();
      // The build both sides would be served from, already there.
      const build = join(cache, `cv-dist-${head}`);
      mkdirSync(build);
      writeFileSync(join(build, 'index.html'), '<!doctype html><title>the build under test</title>');
      writeFileSync(join(build, '.bench-built'), '');
      const out = join(cache, 'out');
      const { code, out: said } = await run('bash', ['scripts/bench-gate.sh', 'HEAD', 'HEAD'], {
        BENCH_CACHE: cache, BENCH_LOCK: join(cache, 'lock'), OUT_DIR: out,
        BASE_PORT: String(other.address().port), HEAD_PORT: String(await freePort()),
        RUNS: '0', CONTINUITY: '0', BENCH_ANYWAY: '1',
      });
      expect(said).toMatch(new RegExp(`port ${other.address().port} is already in use`));
      expect(code).not.toBe(0);
      expect(existsSync(join(out, 'about.txt'))).toBe(false);
    } finally {
      other.close();
    }
  });
});
