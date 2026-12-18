// How the canvas speed gate judges one line of base against head
// (e2e/bench-verdict.mjs prints the tables; this says what each line is).
//
// A line's two figures are the medians of each side's runs. Run on the same
// build twice, those medians still differ: the machine is never quite still,
// and frame figures move in whole 16.7 ms steps. A line is called worse only
// when the difference is both larger than the rule's threshold and larger
// than the runs themselves spread: every head run above every base run. Two
// sets of runs of the same build overlap, so identical code is never marked
// worse by one run that came out slow; a real slowdown moves every run.
//
// Rules:
// - "band": open, a mean and busy time. Worse when head is more than the
//   band (per cent) above base; better when as far below.
// - "step": a p95, press and release frame. Worse when head is more than
//   one frame step (+ 1 ms) above base; better when as far below.
// - "info": the worst frame of a gesture. One frame among hundreds, it is
//   whatever the machine did at that moment: run on the same build it was
//   seen to spread 16 to 57 per cent over five runs. Shown, never judged.

/** One frame at 60 Hz, in ms. */
const FRAME_MS = 1000 / 60;
const STEP = FRAME_MS + 1;

const numbers = (xs) => (xs ?? []).filter((x) => typeof x === "number");

/**
 * Whether every run of `hi` is above every run of `lo`. With no runs given
 * on a side, the medians alone decide.
 */
function apart(hiRuns, loRuns, hi, lo) {
  const h = numbers(hiRuns);
  const l = numbers(loRuns);
  if (h.length === 0 || l.length === 0) return hi > lo;
  return Math.min(...h) > Math.max(...l);
}

/**
 * The verdict on one line: `{ verdict, change, worse }`, where `verdict` is
 * "same", "better", "WORSE (…)", "not measured" or "information", `change`
 * how far head moved from base as printed, and `worse` whether it counts
 * against the gate.
 *
 *   rule      "band" | "step" | "info"
 *   base,head the medians
 *   baseRuns, headRuns  each side's runs of this line, for the spread
 *   band      the band in per cent, for "band"
 */
export function compareLine({ rule, base, head, baseRuns = [], headRuns = [], band = 10 }) {
  if (base === null || base === undefined || head === null || head === undefined) {
    return { verdict: rule === "info" ? "information" : "not measured", change: "-", worse: false };
  }
  if (rule === "band") {
    const d = base === 0 ? null : (100 * (head - base)) / base;
    const change = d === null ? "-" : `${d >= 0 ? "+" : ""}${d.toFixed(1)}%`;
    if (d !== null && d > band && apart(headRuns, baseRuns, head, base)) {
      return { verdict: `WORSE (band ${band}%, every head run above every base run)`, change, worse: true };
    }
    if (d !== null && d < -band && apart(baseRuns, headRuns, base, head)) return { verdict: "better", change, worse: false };
    return { verdict: "same", change, worse: false };
  }
  const d = head - base;
  const change = `${d >= 0 ? "+" : ""}${(d / FRAME_MS).toFixed(1)} steps`;
  if (rule === "info") return { verdict: "information", change, worse: false };
  if (d > STEP && apart(headRuns, baseRuns, head, base)) {
    return { verdict: "WORSE (more than a frame step, every head run above every base run)", change, worse: true };
  }
  if (d < -STEP && apart(baseRuns, headRuns, base, head)) return { verdict: "better", change, worse: false };
  return { verdict: "same", change, worse: false };
}
