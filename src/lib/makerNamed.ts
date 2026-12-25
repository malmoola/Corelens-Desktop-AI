/**
 * The maker a device's own description names: what an LLDP or CDP row, or a
 * controller's list, gives as its platform or its version text. Written as
 * the discovery catalogs write a maker, so a device heard of and one read
 * are of one maker in an inventory. Nothing where the words name none.
 */
const NAMES: readonly (readonly [RegExp, string])[] = [
  [/\bcisco\b|\bnx-os\b/i, 'Cisco'],
  [/\bjuniper\b|\bjunos\b/i, 'Juniper'],
  [/\barista\b/i, 'Arista'],
  [/\bforti(net|gate|switch|ap)/i, 'Fortinet'],
  [/\bpalo alto networks\b/i, 'Palo Alto Networks'],
  [/\baruba|\bprocurve\b/i, 'Aruba (HPE)'],
  [/\bextreme(xos| networks)\b/i, 'Extreme'],
  [/\bhuawei\b/i, 'Huawei'],
  [/\bmikrotik\b/i, 'MikroTik'],
  [/\bruckus\b/i, 'Ruckus (CommScope)'],
  [/\bubiquiti\b|\bedgeos\b/i, 'Ubiquiti'],
  [/\bdell emc\b/i, 'Dell'],
  [/\bcomware\b/i, 'HPE'],
  // Product codes only one maker writes.
  [/^\s*(AIR-|WS-C|N9K-|CP-\d|C9\d{3}|CW9\d{3})/i, 'Cisco'],
  [/^\s*(QFX|EX|SRX|MX)\d{3,4}\b/i, 'Juniper'],
];

export function makerNamed(text: string | null | undefined): string | null {
  return NAMES.find(([says]) => says.test(text ?? ''))?.[1] ?? null;
}
