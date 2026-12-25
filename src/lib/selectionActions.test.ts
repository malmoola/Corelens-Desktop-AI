import { describe, expect, it } from 'vitest';

import { MAX_SSH_AT_ONCE, devicesAmong, diagnoseNames, sshBatch } from './selectionActions';
import type { DeviceNodeData } from '../types/domain';

const data = (over: Partial<DeviceNodeData> = {}): DeviceNodeData =>
  ({ label: 'EXAMPLE-SW', deviceType: 'access-switch', tags: [], ...over }) as DeviceNodeData;
const at = (address: string) => [{ id: address, label: '', address, isPrimary: true }];
const node = (id: string, over: Partial<DeviceNodeData> = {}, type = 'device') => ({ id, type, data: data(over) });
const picked = (id: string, over: Partial<DeviceNodeData> = {}) => ({ id, data: data(over) });

describe('the devices among what is selected', () => {
  it('leaves out notes, and the boxes and text that are drawn as devices', () => {
    const got = devicesAmong([
      node('a', { label: 'EXAMPLE-SW-1' }),
      node('n', {}, 'note'),
      node('box', { deviceType: 'rectangle' }),
      node('b', { label: 'EXAMPLE-FW-1', deviceType: 'firewall' }),
    ]);
    expect(got.map((d) => d.id)).toEqual(['a', 'b']);
    expect(got[1]!.data.label).toBe('EXAMPLE-FW-1');
  });

  it('is empty for a selection of drawings', () => {
    expect(devicesAmong([node('n', {}, 'note'), node('box', { deviceType: 'rectangle' })])).toEqual([]);
  });
});

describe('the names a diagnosis is asked by', () => {
  it('gives each name once, in the order drawn, and none for a blank one', () => {
    expect(
      diagnoseNames([
        picked('a', { label: ' EXAMPLE-SW-1 ' }),
        picked('b', { label: '' }),
        picked('c', { label: 'EXAMPLE-RTR-1' }),
        picked('d', { label: 'EXAMPLE-SW-1' }),
      ]),
    ).toEqual(['EXAMPLE-SW-1', 'EXAMPLE-RTR-1']);
  });
});

describe('which SSH sessions a selection opens', () => {
  it('opens one on each device that has an address and a saved login', () => {
    const got = sshBatch([
      picked('a', { addresses: at('192.0.2.10'), sshCredentialId: 'cred-own' }),
      picked('b', { addresses: at('192.0.2.11') }),
    ], 'cred-project');
    expect(got.open.map((d) => d.id)).toEqual(['a', 'b']);
    expect(got).toMatchObject({ over: 0, noLogin: 0 });
  });

  it('leaves out a device with no address, and one with no login where the project has none', () => {
    const devices = [
      picked('a', { addresses: at('192.0.2.10'), sshCredentialId: 'cred-own' }),
      picked('b', { addresses: at('192.0.2.11') }),
      picked('c', { addresses: [] }),
    ];
    const got = sshBatch(devices);
    expect(got.open.map((d) => d.id)).toEqual(['a']);
    expect(got.noLogin).toBe(2);
    // With a login for the project, only the one with no address is left.
    expect(sshBatch(devices, 'cred-project').noLogin).toBe(1);
  });

  it('opens one session on a device drawn twice', () => {
    const got = sshBatch([
      picked('a', { addresses: at('192.0.2.10') }),
      picked('a-again', { addresses: at('192.0.2.10') }),
      picked('b', { addresses: at('192.0.2.11') }),
    ], 'cred-project');
    expect(got.open.map((d) => d.id)).toEqual(['a', 'b']);
    expect(got).toMatchObject({ over: 0, noLogin: 0 });
  });

  it('stops at the limit and counts what is past it', () => {
    const many = Array.from({ length: MAX_SSH_AT_ONCE + 3 }, (_, i) => picked(`d${i}`, { addresses: at(`192.0.2.${i + 1}`) }));
    const got = sshBatch(many, 'cred-project');
    expect(got.open).toHaveLength(MAX_SSH_AT_ONCE);
    expect(got.open[0]!.id).toBe('d0');
    expect(got.over).toBe(3);
    expect(sshBatch(many, 'cred-project', 2).open.map((d) => d.id)).toEqual(['d0', 'd1']);
  });

  it('opens nothing where no selected device can be logged in to', () => {
    expect(sshBatch([picked('a'), picked('b', { addresses: at('192.0.2.11') })])).toEqual({ open: [], over: 0, noLogin: 2 });
  });
});
