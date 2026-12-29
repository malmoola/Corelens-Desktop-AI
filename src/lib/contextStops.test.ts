import { describe, expect, it } from 'vitest';

import { contextStops, inK, nearestStop } from './contextStops';

describe('the context length slider', () => {
  it('goes to 256K where nothing says what the model holds, and to its most where something does', () => {
    expect(inK(contextStops(null).at(-1)!)).toBe('256K');
    expect(contextStops(131072).at(-1)).toBe(131072);
    expect(contextStops(202752).at(-1)).toBe(202752);
    expect(contextStops(1048576).at(-1)).toBe(1048576);
  });

  it('stands at the stop nearest a number that was typed', () => {
    const stops = contextStops(262144);
    expect(stops[nearestStop(stops, 65536)]).toBe(65536);
    expect(stops[nearestStop(stops, 70000)]).toBe(65536);
    expect(stops[nearestStop(stops, 9_999_999)]).toBe(262144);
  });

  it('names a stop as people do', () => {
    expect(inK(65536)).toBe('64K');
    expect(inK(5000)).toBe('5000');
  });
});
