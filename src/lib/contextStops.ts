/**
 * The stops of the context length slider, in tokens.
 *
 * A model's context is a number of tokens the slider would be useless over
 * one by one, and people name it in round steps: 32K, 64K, 128K. Any other
 * number is typed in the field beside it.
 */
const STOPS = [8, 16, 32, 64, 96, 128, 192, 256, 512, 1024].map((k) => k * 1024);

/** The furthest the slider goes where nothing says what the model holds. */
const USUAL_MOST = 256 * 1024;

/** The stops up to `max`, which is itself the last one where a model holds a
 *  number that is none of them. */
export function contextStops(max: number | null | undefined): number[] {
  const most = max && max >= STOPS[0]! ? max : USUAL_MOST;
  const stops = STOPS.filter((s) => s <= most);
  if (max && stops[stops.length - 1] !== most) stops.push(most);
  return stops;
}

/** The stop nearest `tokens`, by its place among `stops`. */
export function nearestStop(stops: readonly number[], tokens: number): number {
  let best = 0;
  stops.forEach((s, i) => {
    if (Math.abs(s - tokens) < Math.abs(stops[best]! - tokens)) best = i;
  });
  return best;
}

/** `65536` as `64K`; a number that is no whole K as it is. */
export function inK(tokens: number): string {
  return tokens % 1024 === 0 ? `${tokens / 1024}K` : String(tokens);
}
