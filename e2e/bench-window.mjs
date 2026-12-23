// What a gesture is measured over, for bench-lib.mjs: kept apart from the
// browser so that it can be tested (scripts/bench-gate.test.mjs).

/** How long after the last input a gesture's frames are still counted: the
 *  work the release scheduled lands in them. */
export const TAIL_MS = 250;

/**
 * The frames a gesture is measured over: from the first one recorded to the
 * first drawn more than `tailMs` after the last input the page handled.
 *
 * Counted from the last input handled, on the page's clock, not from the
 * last one sent: an engine that takes input faster than it draws is still
 * working through what it was sent when the sender has finished, and a
 * clock stopped then measured the few quick frames at the start and none of
 * the slow ones. With no input at all (an idle page) every frame counts.
 */
export function gestureFrames(frames, inputs, tailMs = TAIL_MS) {
  if (inputs.length === 0) return frames;
  const end = inputs[inputs.length - 1][1] + tailMs;
  const n = frames.findIndex((t) => t > end);
  return n < 0 ? frames : frames.slice(0, n + 1);
}

/**
 * Whether the page has finished a gesture, from what it reports: nothing
 * handled, drawn late or kept busy for the tail, and a frame drawn since
 * the last input. A page sent no input is finished after the tail.
 */
export function caughtUp({ handled, sinceInputMs, framesAfter, sinceBusyMs }, tailMs = TAIL_MS) {
  if (handled === 0) return true;
  return sinceInputMs >= tailMs && framesAfter >= 2 && sinceBusyMs >= tailMs;
}
