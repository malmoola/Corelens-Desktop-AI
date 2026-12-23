import { describe, expect, it } from 'vitest';

import { fatten, keptJson, leanJson, leanWhenShorter, LongStrings, LONG_STRING, parseKept, wholeOf } from './longStrings';

const picture = (seed: string) => `data:image/svg+xml;base64,${seed.repeat(LONG_STRING)}`;

describe('JSON with its long strings written once', () => {
  it('writes a picture many devices carry once, and gives each device it back', () => {
    const art = picture('A');
    const other = picture('B');
    const nodes = Array.from({ length: 50 }, (_, i) => ({ id: `n${i}`, data: { label: `Device ${i}`, imageDataUrl: i % 2 ? art : other } }));
    const text = keptJson({ savedAt: 5, document: { pages: [{ nodes }] } });
    // Fifty devices, two pictures: little more than the two.
    expect(text.length).toBeLessThan(art.length + other.length + 50 * 120);
    expect(JSON.stringify({ document: { pages: [{ nodes }] } }).length).toBeGreaterThan(25 * (art.length + other.length));
    const back = parseKept(text) as { savedAt: number; document: { pages: { nodes: typeof nodes }[] } };
    expect(back.savedAt).toBe(5);
    expect(back.document.pages[0]!.nodes).toEqual(nodes);
  });

  it('leaves what is under the length alone, so the text reads as the document does', () => {
    const doc = { pages: [{ nodes: [{ id: 'a', position: { x: 1, y: 2 }, data: { label: 'Core' } }] }] };
    const text = keptJson({ savedAt: 1, document: doc });
    expect((JSON.parse(text) as { document: typeof doc }).document).toEqual(doc);
  });

  it('gives back a string that starts with the mark itself', () => {
    const odd = { a: '\u0001#3', b: '\u0001', c: ['\u0001\u0001x', 'plain'], d: '#1' };
    expect(parseKept(keptJson({ odd })).odd).toEqual(odd);
  });

  it('keeps every kind of value JSON keeps', () => {
    const value = { n: 1.5, t: true, f: false, z: null, s: '', list: [1, 'two', null, [picture('C')]], deep: { deeper: { art: picture('D') } } };
    expect(parseKept(keptJson({ value })).value).toEqual(value);
  });

  it('reads plain JSON, as the copy kept by an earlier version is', () => {
    const plain = JSON.stringify({ savedAt: 9, document: { pages: [] } });
    expect(parseKept(plain)).toEqual({ savedAt: 9, document: { pages: [] } });
  });

  it('gives one string one number, whenever it is met', () => {
    const longs = new LongStrings();
    const art = picture('E');
    const first = leanJson({ art }, longs.numberOf);
    const second = leanJson({ other: picture('F'), art }, longs.numberOf);
    expect(longs.all()).toEqual([art, picture('F')]);
    expect(fatten(JSON.parse(first), longs.at)).toEqual({ art });
    expect(fatten(JSON.parse(second), longs.at)).toEqual({ other: picture('F'), art });
  });

  it('refuses a text whose string is not there, rather than leaving a mark in the document', () => {
    const longs = new LongStrings();
    const text = leanJson({ art: picture('G') }, longs.numberOf);
    expect(() => fatten(JSON.parse(text), () => undefined)).toThrow();
  });
});

describe('a value sent lean when that is shorter', () => {
  const long = 'p'.repeat(LONG_STRING);
  const other = 'q'.repeat(LONG_STRING + 5);

  it('counts what each repeat of a long string saves, and nothing for a string met once', () => {
    const value = { a: long, b: [long, other, { c: long }], d: 'short', e: 'short' };
    // Two repeats of `long`; `other` is there once.
    expect(leanWhenShorter(value, 2 * LONG_STRING + 1)).toBeNull();
    const lean = leanWhenShorter(value, 2 * LONG_STRING)!;
    expect(lean.strings).toEqual([long, other]);
    expect(lean.text).not.toContain('ppp');
    expect(lean.text).not.toContain('qqq');
    expect(wholeOf(lean)).toEqual(value);
  });

  it('reads back a string that starts as a mark does, and one that is a mark to the eye', () => {
    const value = { typed: '\u0001note', looks: '\u0001#0', pictures: [long, long] };
    const lean = leanWhenShorter(value, 1)!;
    expect(wholeOf(lean)).toEqual(value);
  });

  it('a value with no long string twice is never lean', () => {
    expect(leanWhenShorter({ a: long, b: other, c: [1, null, true] }, 1)).toBeNull();
    expect(leanWhenShorter({ a: long, b: long }, 0)).not.toBeNull();
  });
});
