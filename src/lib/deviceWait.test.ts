import { describe, expect, it } from 'vitest';
import { DEVICE_WAIT_CHOICES, DEVICE_WAIT_DEFAULT, deviceWaitOf } from './deviceWait';

describe('the wait for a slow device', () => {
  it('is one of the choices, or the default', () => {
    expect(DEVICE_WAIT_CHOICES).toContain(DEVICE_WAIT_DEFAULT);
    expect(deviceWaitOf('120')).toBe(120);
    for (const other of [null, undefined, '', '45', 'soon']) expect(deviceWaitOf(other)).toBe(DEVICE_WAIT_DEFAULT);
  });
});
