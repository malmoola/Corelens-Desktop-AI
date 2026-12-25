/**
 * The short form of an interface name, as a diagram writes it.
 *
 * CDP reports `GigabitEthernet0/1` and LLDP reports `Gi0/1` for the same port,
 * so a diagram built from both is inconsistent as well as cramped — five long
 * names leaving one switch overlap each other whatever else is done about
 * spacing. The full name is kept on the link's notes, not thrown away.
 */
export function shortInterface(name: string): string {
  const trimmed = name.trim();
  // Longest first: TenGigabitEthernet must not match the Ethernet rule.
  const forms: [RegExp, string][] = [
    [/^TwentyFiveGigE/i, 'Twe'],
    [/^TenGigabitEthernet/i, 'Te'],
    [/^FiveGigabitEthernet/i, 'Fi'],
    [/^TwoGigabitEthernet/i, 'Tw'],
    [/^AppGigabitEthernet/i, 'Ap'],
    [/^HundredGigabitEthernet/i, 'Hu'],
    [/^HundredGigE/i, 'Hu'],
    [/^FortyGigabitEthernet/i, 'Fo'],
    [/^FortyGigE/i, 'Fo'],
    [/^GigabitEthernet/i, 'Gi'],
    [/^FastEthernet/i, 'Fa'],
    [/^Port-channel/i, 'Po'],
    [/^TenGigE/i, 'Te'],
    // NX-OS writes its own ports as Eth1/1, and on Nexus every port is an
    // "Ethernet" whatever its speed, so this is the common case rather than
    // the ancient 10Mb one.
    [/^Ethernet/i, 'Eth'],
    [/^Vlan/i, 'Vl'],
    [/^mgmt/i, 'mgmt'],
    [/^Loopback/i, 'Lo'],
  ];
  for (const [pattern, prefix] of forms) {
    if (pattern.test(trimmed)) return trimmed.replace(pattern, prefix);
  }
  return trimmed;
}

/** How Comware and VRP write a port in their tables, and in full, onto the
 *  one form a port is compared by. */
const ALSO_WRITTEN: [RegExp, string][] = [
  [/^(?:ten-gigabitethernet|xgigabitethernet|xge)(?=\d)/, 'te'],
  [/^(?:twenty-fivegige|25ge)(?=\d)/, 'twe'],
  [/^(?:fortygige|fge|40ge)(?=\d)/, 'fo'],
  [/^(?:hundredgige|hge|100ge)(?=\d)/, 'hu'],
  [/^ge(?=\d)/, 'gi'],
  [/^(?:bridge-aggregation|bagg)(?=\d)/, 'bagg'],
  [/^(?:vl-interface|vlan-interface|vlif|vlanif|vl)(?=\d)/, 'vl'],
];

/** A port to compare by: two spellings of one port of one device give the same. */
export function portKey(name: string | null | undefined): string {
  const short = shortInterface(name ?? '').trim().toLowerCase();
  for (const [pattern, prefix] of ALSO_WRITTEN) if (pattern.test(short)) return short.replace(pattern, prefix);
  return short;
}
