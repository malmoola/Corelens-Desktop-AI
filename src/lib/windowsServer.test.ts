import { describe, expect, it } from 'vitest';

import { drawnAsServer, showsWindowsServer } from './windowsServer';

describe('which devices may be Windows servers', () => {
  it('a device drawn as a server of some kind may be one', () => {
    for (const type of ['server', 'vm', 'vm-host', 'application', 'database']) {
      expect(drawnAsServer(type), type).toBe(true);
      expect(showsWindowsServer({ deviceType: type }), type).toBe(true);
    }
  });

  it('a network device is none, however it is drawn', () => {
    for (const type of ['switch', 'router', 'firewall', 'access-point', 'cloud']) {
      expect(drawnAsServer(type), type).toBe(false);
      expect(showsWindowsServer({ deviceType: type }), type).toBe(false);
      expect(showsWindowsServer({ deviceType: type, ownLoginKind: 'ssh' }), type).toBe(false);
    }
  });

  it('a device whose own login is saved for Windows is shown as one', () => {
    expect(showsWindowsServer({ deviceType: 'switch', ownLoginKind: 'windows' })).toBe(true);
    expect(showsWindowsServer({ deviceType: 'switch', ownLoginKind: null })).toBe(false);
  });
});
