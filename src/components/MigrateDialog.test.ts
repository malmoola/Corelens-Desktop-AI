import { describe, expect, it } from 'vitest';

import { mapsToZones, TARGET_LABELS } from './MigrateDialog';

describe('the migration targets', () => {
  it('names every target the translation can be written for', () => {
    expect(TARGET_LABELS).toEqual({ asa: 'Cisco ASA', fortios: 'FortiOS', panos: 'PAN-OS', srx: 'Juniper SRX' });
  });

  it('maps to zones only where the target rules name zones', () => {
    expect(['asa', 'fortios', 'panos', 'srx'].filter(mapsToZones)).toEqual(['panos', 'srx']);
  });
});
