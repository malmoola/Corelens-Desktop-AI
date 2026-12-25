import { describe, expect, it } from 'vitest';
import { typedPort } from './typedPort';

describe('a port typed into a form', () => {
  it('is a whole number from 1 to 65535', () => {
    expect(typedPort('22')).toBe(22);
    expect(typedPort(' 8022 ')).toBe(8022);
    expect(typedPort('65535')).toBe(65535);
  });
  it('is nothing when empty, out of range or not a number', () => {
    for (const s of ['', '0', '65536', '70000', '22.5', '-1', 'ssh', '1e3']) expect(typedPort(s)).toBeNull();
  });
});
