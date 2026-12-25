import { describe, expect, it } from 'vitest';

import { makerNamed } from './makerNamed';

describe('the maker a description names', () => {
  it('is read from its name, its system or a product code of its', () => {
    for (const [text, maker] of [
      ['cisco C9120AXI-B', 'Cisco'],
      ['C9120AXI-B', 'Cisco'],
      ['AIR-AP2802I-E-K9', 'Cisco'],
      ['Juniper Networks, Inc. ex2300-48p Ethernet Switch, kernel JUNOS 21.4R3-S5.4', 'Juniper'],
      ['ex2300-48p', 'Juniper'],
      ['MikroTik RouterOS 7.14.3 (stable) hEX', 'MikroTik'],
      ['Smart managed switch, LLDP only', null],
      ['Debian GNU/Linux 12 (bookworm)', null],
      ['Cumulus Linux version 4.4.0 running on x86', null],
      ['515', null],
      [null, null],
    ] as const) expect(makerNamed(text), String(text)).toBe(maker);
  });
});
