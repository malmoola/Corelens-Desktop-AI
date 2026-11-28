import { describe, expect, it } from 'vitest';

import { rolesByNameAndAddress } from './BackupChecks';

describe('the roles a backup check is sent', () => {
  it('names each device by what it is drawn as and by each of its addresses', () => {
    const roles = rolesByNameAndAddress([
      { label: 'Core 1', role: 'core', addresses: [{ address: '192.0.2.10' }, { address: ' 198.51.100.10 ' }] },
      { label: 'LAB-FW', role: ' firewall ', addresses: [] },
      { label: 'No role', addresses: [{ address: '192.0.2.99' }] },
    ]);
    expect(roles).toEqual({ 'Core 1': 'core', '192.0.2.10': 'core', '198.51.100.10': 'core', 'LAB-FW': 'firewall' });
  });

  it('the first device to claim a name or an address keeps it', () => {
    const roles = rolesByNameAndAddress([
      { label: 'SW', role: 'access', addresses: [{ address: '192.0.2.1' }] },
      { label: 'SW', role: 'core', addresses: [{ address: '192.0.2.1' }] },
    ]);
    expect(roles).toEqual({ SW: 'access', '192.0.2.1': 'access' });
  });
});
