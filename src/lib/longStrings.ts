/**
 * JSON with its long strings written once.
 *
 * A device drawn with a stencil carries the stencil's picture, some tens of
 * thousands of characters, and a page of such devices carries it once per
 * device. In memory that is one string, shared. Written out as JSON it is
 * written again for every device: a thousand devices come to more than
 * twenty megabytes, most of it a dozen pictures repeated, which takes a
 * tenth of a second to write and does not fit where the copy kept against a
 * crash is kept.
 *
 * Here a long string is replaced in the text by a short mark that gives its
 * number, and the strings themselves are kept beside the text, each once.
 */

/** A string this long, or longer, is kept once and referred to. */
export const LONG_STRING = 512;

/** What a mark starts with. No text a person types starts with it; a string
 *  that does is written with it doubled, and read back as it was. */
const MARK = '\u0001';

/**
 * A value's JSON, with each long string replaced by a mark. `numberOf` gives
 * the number a long string goes by, the same number for the same string.
 */
export function leanJson(value: unknown, numberOf: (long: string) => number): string {
  return JSON.stringify(value, (_key, v: unknown) => {
    if (typeof v !== 'string') return v;
    if (v.length >= LONG_STRING) return `${MARK}#${numberOf(v)}`;
    return v.charCodeAt(0) === 1 ? MARK + v : v;
  });
}

/**
 * Puts the long strings back into what `leanJson`'s text was parsed to, in
 * place, and returns it. `at` gives the string that goes by a number; a
 * number it does not know is an error, as the text cannot be made whole.
 */
export function fatten<T>(value: T, at: (number: number) => string | undefined): T {
  const whole = (s: string): string => {
    if (s.charCodeAt(1) !== 35) return s.slice(1);
    const long = at(Number(s.slice(2)));
    if (long === undefined) throw new Error('a long string is missing');
    return long;
  };
  const walk = (v: unknown): unknown => {
    if (typeof v === 'string') return v.charCodeAt(0) === 1 ? whole(v) : v;
    if (v === null || typeof v !== 'object') return v;
    if (Array.isArray(v)) {
      for (let i = 0; i < v.length; i++) {
        const x: unknown = v[i];
        if (typeof x === 'string' ? x.charCodeAt(0) === 1 : x !== null && typeof x === 'object') v[i] = walk(x);
      }
      return v;
    }
    const o = v as Record<string, unknown>;
    for (const k of Object.keys(o)) {
      const x = o[k];
      if (typeof x === 'string' ? x.charCodeAt(0) === 1 : x !== null && typeof x === 'object') o[k] = walk(x);
    }
    return v;
  };
  return walk(value) as T;
}

/** The long strings met so far, each under one number. */
export class LongStrings {
  private readonly numbers = new Map<string, number>();
  private readonly strings: string[] = [];

  numberOf = (long: string): number => {
    let n = this.numbers.get(long);
    if (n === undefined) {
      n = this.strings.length;
      this.strings.push(long);
      this.numbers.set(long, n);
    }
    return n;
  };

  at = (number: number): string | undefined => this.strings[number];

  /** Every string, in the order of their numbers. */
  all(): string[] {
    return [...this.strings];
  }
}

/**
 * A value as JSON text that holds its long strings once: what is kept
 * against a crash. `parseKept` reads it, and reads plain JSON as well.
 */
export function keptJson(fields: Record<string, unknown>): string {
  const longs = new LongStrings();
  const parts = Object.entries(fields)
    .filter(([, v]) => v !== undefined)
    .map(([k, v]) => `${JSON.stringify(k)}:${leanJson(v, longs.numberOf)}`);
  return `{"longStrings":${JSON.stringify(longs.all())}${parts.length ? ',' : ''}${parts.join(',')}}`;
}

/** What `keptJson` wrote, whole again; plain JSON comes back as it is. */
export function parseKept(text: string): Record<string, unknown> {
  const kept = JSON.parse(text) as Record<string, unknown>;
  const longs = kept.longStrings;
  if (!Array.isArray(longs)) return kept;
  delete kept.longStrings;
  return fatten(kept, (n) => longs[n] as string | undefined);
}

/** A value as `leanJson`'s text, with its long strings beside it. */
export interface LeanText {
  text: string;
  strings: string[];
}

/**
 * A value as lean text and its long strings, when writing each long string
 * once is shorter by `atLeast` characters or more; null when it is not, and
 * the value is as well sent as it is. `wholeOf` reads it back.
 */
export function leanWhenShorter(value: unknown, atLeast: number): LeanText | null {
  const longs = new LongStrings();
  let known = 0;
  let shorter = 0;
  const text = leanJson(value, (long) => {
    const n = longs.numberOf(long);
    if (n < known) shorter += long.length;
    else known = n + 1;
    return n;
  });
  return shorter >= atLeast ? { text, strings: longs.all() } : null;
}

/** What `leanWhenShorter` wrote, whole again. */
export function wholeOf<T>(lean: LeanText): T {
  return fatten(JSON.parse(lean.text) as T, (n) => lean.strings[n]);
}
