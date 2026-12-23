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

import { compareLine } from '../e2e/bench-compare.mjs';
import { caughtUp, gestureFrames } from '../e2e/bench-window.mjs';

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
function benchRun(n, ms = 20, { p95 = 33.3, max = 50 } = {}) {
  const gesture = (extra) => ({ meanMs: ms, p95Ms: p95, maxMs: max, over50Pct: 0, busyMs: 100, frames: 150, steps: 150, styleWrites: 150, ...extra });
  return {
    run: n, size: 500, links: 2000, linkSum: 4242, linkSumKnown: true, engine: 'chromium',
    open: { wallMs: 1500, countsMs: 1200, full: true, drawnNodes: 500, wantNodes: 500, drawnEdges: 2000, wantEdges: 2000, old: { wallMs: 1400 } },
    monitoring: null,
    scenarios: {
      idle: { meanMs: 16.7, p95Ms: 16.7, maxMs: 16.7, frames: 120, steps: 0 },
      pan: gesture({ firstMs: 33.3, worstAfterFirstMs: max }),
      zoom: gesture({ firstMs: 33.3, worstAfterFirstMs: max }),
      drag: gesture({ pressMs: 50, releaseMs: 33.3 }),
    },
  };
}

function writeRun(dir, row, side, i, { ms = 20, steps = 150, empty = false, p95, max } = {}) {
  const config = { row: row.replace(/steps\d+$/, ''), links: 2000, pathType: 'smoothstep', labels: false, art: false, monitor: false, zoom: 'fit', drag2: null, steps, runs: 1, browser: 'chromium', check: false, monitorRate: 60 };
  const results = empty ? [] : [{ size: 500, runs: [benchRun(1, ms, { p95, max })], median: null, check: null }];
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

describe('one line of base against head', () => {
  const STEP = 1000 / 60;

  it('shows a worst frame for information and never counts it, however far it moved', () => {
    const v = compareLine({ rule: 'info', base: 50, head: 200, baseRuns: [50, 50, 50], headRuns: [200, 200, 200] });
    expect(v.verdict).toBe('information');
    expect(v.worse).toBe(false);
    expect(v.change).toBe('+9.0 steps');
  });

  it('calls a frame line worse only past a step and when every head run is above every base run', () => {
    // Medians two steps apart, but the runs overlap: what runs of one build do.
    const noise = compareLine({ rule: 'step', base: 2 * STEP, head: 4 * STEP, baseRuns: [2 * STEP, 2 * STEP, 4 * STEP], headRuns: [4 * STEP, 4 * STEP, 2 * STEP] });
    expect(noise).toMatchObject({ verdict: 'same', worse: false });
    // Every run a step and more slower.
    const slower = compareLine({ rule: 'step', base: 2 * STEP, head: 4 * STEP, baseRuns: [2 * STEP, 2 * STEP, 2 * STEP], headRuns: [4 * STEP, 4 * STEP, 3.5 * STEP] });
    expect(slower.worse).toBe(true);
    expect(slower.verdict).toMatch(/^WORSE/);
    // Apart, but within a step.
    expect(compareLine({ rule: 'step', base: 33.3, head: 40, baseRuns: [33.3], headRuns: [40] }).worse).toBe(false);
  });

  it('calls a band line worse only past the band and when the runs do not overlap', () => {
    expect(compareLine({ rule: 'band', base: 100, head: 120, baseRuns: [95, 100, 125], headRuns: [118, 120, 99] })).toMatchObject({ verdict: 'same', worse: false, change: '+20.0%' });
    expect(compareLine({ rule: 'band', base: 100, head: 120, baseRuns: [95, 100, 105], headRuns: [118, 120, 125] })).toMatchObject({ worse: true });
    expect(compareLine({ rule: 'band', base: 100, head: 108, baseRuns: [100], headRuns: [108], band: 10 }).worse).toBe(false);
    expect(compareLine({ rule: 'band', base: 100, head: 108, baseRuns: [100], headRuns: [108], band: 5 }).worse).toBe(true);
  });

  it('calls a line better on the same terms', () => {
    expect(compareLine({ rule: 'band', base: 100, head: 80, baseRuns: [98, 100, 102], headRuns: [78, 80, 82] }).verdict).toBe('better');
    expect(compareLine({ rule: 'band', base: 100, head: 80, baseRuns: [78, 100, 102], headRuns: [99, 80, 82] }).verdict).toBe('same');
    expect(compareLine({ rule: 'step', base: 4 * STEP, head: 2 * STEP, baseRuns: [4 * STEP], headRuns: [2 * STEP] }).verdict).toBe('better');
  });

  it('with no runs given, decides by the medians alone', () => {
    expect(compareLine({ rule: 'step', base: 16.7, head: 50 }).worse).toBe(true);
    expect(compareLine({ rule: 'band', base: 100, head: 150 }).worse).toBe(true);
  });

  it('says a line not measured on a side', () => {
    expect(compareLine({ rule: 'step', base: null, head: 50 })).toMatchObject({ verdict: 'not measured', worse: false });
    expect(compareLine({ rule: 'info', base: 50, head: null })).toMatchObject({ verdict: 'information', worse: false });
  });
});

describe('the verdict on one build against itself', RUNS_A_PROCESS, () => {
  it('marks no line worse when worst and p95 frames spread as runs of one build do', async () => {
    const dir = tempDir();
    writeFileSync(join(dir, 'plan.json'), JSON.stringify({ rows: ['G1'], runs: 5 }));
    // Worst frames 50 to 117 ms, head's median far above base's; p95 33 or 50 ms on either side.
    const base = [[33.3, 50], [33.3, 66.7], [50, 50], [33.3, 83.3], [33.3, 50]];
    const head = [[50, 116.7], [33.3, 100], [50, 116.7], [33.3, 50], [50, 100]];
    base.forEach(([p95, max], i) => writeRun(dir, 'G1', 'base', i + 1, { p95, max }));
    head.forEach(([p95, max], i) => writeRun(dir, 'G1', 'head', i + 1, { p95, max }));
    const { code, out } = await verdict(dir);
    expect(out).toMatch(/drag worst\s.*information/);
    expect(out).toMatch(/pan worst after first\s.*information/);
    expect(out).not.toMatch(/WORSE/);
    expect(out).toMatch(/VERDICT: no line worse than base/);
    expect(code).toBe(0);
  });

  it('still marks worse a p95 that every head run puts a step and more above every base run', async () => {
    const dir = tempDir();
    writeFileSync(join(dir, 'plan.json'), JSON.stringify({ rows: ['G1'], runs: 3 }));
    for (const i of [1, 2, 3]) {
      writeRun(dir, 'G1', 'base', i, { p95: 33.3 });
      writeRun(dir, 'G1', 'head', i, { p95: 66.7 });
    }
    const { code, out } = await verdict(dir);
    expect(out).toMatch(/drag p95.*WORSE/);
    expect(out).toMatch(/VERDICT: \d+ line\(s\) worse than base/);
    expect(code).toBe(1);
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

describe('what a gesture is measured over', () => {
  // Frames 16 ms apart while the page keeps up, then one every 400 ms while
  // it works through input it was sent faster than it could draw.
  const quick = Array.from({ length: 20 }, (_, i) => i * 16);
  const slow = Array.from({ length: 10 }, (_, i) => 320 + (i + 1) * 400);
  const frames = [...quick, ...slow, 4336, 4352, 4368, 4700, 4716, 4732];
  /** The inputs as the page handled them: the last one in the last slow frame. */
  const inputs = [['pointerdown', 10, 0], ['pointermove', 30, 0], ['pointermove', 2000, 0], ['pointerup', 4300, 0]];

  it('runs to the last input the page handled, not the last one sent', () => {
    // Every input was sent in the first 300 ms: a clock stopped 250 ms after
    // that would have counted the quick frames and one slow one.
    const counted = gestureFrames(frames, inputs);
    const gaps = counted.slice(1).map((t, i) => t - counted[i]);
    expect(gaps.filter((g) => g >= 400)).toHaveLength(10);
    // And no further than the tail after it: the idle frames that follow
    // would thin the mean out.
    expect(counted.at(-1)).toBe(4700);
  });

  it('counts every frame of a page that was sent nothing', () => {
    expect(gestureFrames(frames, [])).toBe(frames);
  });

  it('counts them all when the page drew nothing after the tail', () => {
    expect(gestureFrames(quick, [['wheel', 300, -1]])).toEqual(quick);
  });

  it('a page is not finished while it is handling input, drawing late or has not drawn since', () => {
    const done = { handled: 150, sinceInputMs: 400, framesAfter: 5, sinceBusyMs: 400 };
    expect(caughtUp(done)).toBe(true);
    expect(caughtUp({ ...done, sinceInputMs: 40 })).toBe(false);
    expect(caughtUp({ ...done, sinceBusyMs: 100 })).toBe(false);
    expect(caughtUp({ ...done, framesAfter: 0 })).toBe(false);
    // Nothing sent: an idle page is measured for as long as it was left.
    expect(caughtUp({ handled: 0, sinceInputMs: 0, framesAfter: 0, sinceBusyMs: 0 })).toBe(true);
  });
});
