import { afterEach, describe, expect, it, vi } from 'vitest';

import { ipc } from './ipc';
import { formatKnown, knownListText, knownMatch, knownValue, onKnownEndpointsSaved, parseKnownList, readKnownEndpoints, saveKnownEndpoints } from './knownEndpoints';

describe('the known-device list', () => {
  it('reads a MAC or a maker prefix however it is punctuated', () => {
    expect(knownValue('00:00:5E:00:53:01')).toBe('00005e005301');
    expect(knownValue('0000.5e00.5301')).toBe('00005e005301');
    expect(knownValue('00-00-5E-00-53-01')).toBe('00005e005301');
    expect(knownValue('00-00-5e')).toBe('00005e');
    expect(knownValue('00005E')).toBe('00005e');
    for (const bad of ['', 'printer', '00:00:5e:00', '00:00:5e:00:53:01:02', 'zz:zz:zz']) {
      expect(knownValue(bad), bad).toBeNull();
    }
  });

  it('matches a MAC by itself and by its maker prefix, in any spelling', () => {
    const list = [
      { value: '00005e005301', note: 'printer' },
      { value: '0050c2', note: 'cameras' },
    ];
    expect(knownMatch('0000.5e00.5301', list)?.note).toBe('printer');
    expect(knownMatch('00:00:5E:00:53:01', list)?.note).toBe('printer');
    expect(knownMatch('00-50-C2-00-00-01', list)?.note).toBe('cameras');
    expect(knownMatch('0050.c2ab.cdef', list)?.note).toBe('cameras');
    expect(knownMatch('00:00:5e:00:53:02', list)).toBeNull();
    expect(knownMatch('not a mac', list)).toBeNull();
    expect(knownMatch(null, list)).toBeNull();
    // A prefix is matched from the start only.
    expect(knownMatch('aa:00:50:c2:00:01', list)).toBeNull();
  });

  it('takes one entry a line with its note, and gives back what does not read', () => {
    const { entries, bad } = parseKnownList(
      [
        '# printers and cameras',
        '00:00:5e:00:53:01 Printer 2F',
        '0050.c200.0001',
        '00 50 c2 cameras # every one of them',
        '00:00:5e cafe',
        '',
        'printer-3f',
        '00:00:5e:00:53:01 listed twice',
      ].join('\n'),
    );
    expect(entries).toEqual([
      { value: '00005e005301', note: 'Printer 2F' },
      { value: '0050c2000001', note: '' },
      { value: '0050c2', note: 'cameras every one of them' },
      { value: '00005e', note: 'cafe' },
    ]);
    expect(bad).toEqual(['printer-3f']);
    expect(parseKnownList(knownListText(entries)).entries).toEqual(entries);
    expect(formatKnown('0050c2')).toBe('00:50:c2');
  });

  it('reads the stored setting, and a stored value that is not a list as none', () => {
    expect(readKnownEndpoints('[{"value":"00:00:5E","note":"maker"},{"value":"nope"},{"note":"x"}]')).toEqual([
      { value: '00005e', note: 'maker' },
    ]);
    expect(readKnownEndpoints('not json')).toEqual([]);
    expect(readKnownEndpoints('{"value":"00005e"}')).toEqual([]);
    expect(readKnownEndpoints(undefined)).toEqual([]);
  });
});

describe('saving the known-device list', () => {
  afterEach(() => vi.restoreAllMocks());

  it('tells every open view that judges by it, so none keeps judging by the list before', async () => {
    const set = vi.spyOn(ipc, 'setSetting').mockResolvedValue();
    let heard = 0;
    const stop = onKnownEndpointsSaved(() => { heard += 1; });
    await saveKnownEndpoints([{ value: '00005e', note: 'lab' }]);
    expect(set).toHaveBeenCalledWith('knownEndpoints', JSON.stringify([{ value: '00005e', note: 'lab' }]));
    expect(heard).toBe(1);
    stop();
    await saveKnownEndpoints([]);
    expect(set).toHaveBeenLastCalledWith('knownEndpoints', null);
    expect(heard).toBe(1);
  });

  it('a save that failed tells no one', async () => {
    vi.spyOn(ipc, 'setSetting').mockRejectedValue(new Error('refused'));
    let heard = 0;
    const stop = onKnownEndpointsSaved(() => { heard += 1; });
    await expect(saveKnownEndpoints([{ value: '00005e', note: '' }])).rejects.toThrow('refused');
    expect(heard).toBe(0);
    stop();
  });
});
