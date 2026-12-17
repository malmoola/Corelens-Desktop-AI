import { describe, expect, it } from 'vitest';

import { DEFAULT_ENGINES, enginesInUse } from './sessionEngineSwitch';

const on = (...engines: ('rust' | 'sidecar')[]) => engines.map((engine) => ({ engine }));

describe('which engines a collection\'s sessions go through', () => {
  it('is the Rust engine for every OS as shipped, with nothing chosen and the switch off', () => {
    expect(enginesInUse(on('rust', 'rust', 'rust'))).toEqual({ anyRust: true, everyRust: true });
  });

  it('is both while one OS goes through the sidecar', () => {
    expect(enginesInUse(on('rust', 'sidecar', 'rust'))).toEqual({ anyRust: true, everyRust: false });
  });

  it('is the sidecar alone when no OS is on the Rust engine', () => {
    expect(enginesInUse(on('sidecar', 'sidecar'))).toEqual({ anyRust: false, everyRust: false });
  });

  it('is the Rust engine for every OS until the backend has answered, as it is by default', () => {
    expect(DEFAULT_ENGINES).toEqual({ anyRust: true, everyRust: true });
  });

  it('claims nothing from a list with no OS in it', () => {
    expect(enginesInUse([])).toEqual({ anyRust: false, everyRust: false });
  });
});
