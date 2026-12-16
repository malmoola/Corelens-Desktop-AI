# Catalyst 9000 on IOS-XE 17, reconstructed from documentation and public output

No Catalyst 9000 has been captured for these. Each reply is laid out the
way public IOS-XE 16/17 output from Catalyst 9000 switches is laid out, with
every name, address and MAC invented (documentation ranges and locally
administered MACs). They stand in for a capture until one exists, and are
kept apart from `../../fixtures`, which holds real captures only, and
nothing read from them counts as verified against hardware.

One switch, `C9K-ACC-A`, a two-member stack: member 1 and member 2 each
with an uplink module (`1/1/x`, `2/1/x`), access ports `1/0/x`.

Where each layout comes from:

- `show_lldp_neighbors_detail.txt`: a Catalyst 9000 on 17.6.5, ntc-templates
  `tests/cisco_ios/show_lldp_neighbors_detail/cisco_ios_show_lldp_neighbors_detail_01.raw`
  (vendored under `resources/templates/tests/`; upstream
  https://github.com/networktocode/ntc-templates/tree/master/tests/cisco_ios/show_lldp_neighbors_detail):
  the `CAT9K_IOSXE` banner as the system description, `Peer Source MAC`
  straight after `Vlan ID`, abbreviated `Local Intf` and `Port id`.
- `show_cdp_neighbors_detail.txt`: Catalyst 9300 and 9500 on 17.10 and 17.12,
  genieparser's IOS-XE `ShowCdpNeighborsDetail` outputs 10 and 11
  (https://github.com/CiscoTestAutomation/genieparser/tree/master/src/genie/libs/parser/iosxe/tests/ShowCdpNeighborsDetail/cli/equal):
  `Peer Source MAC` after `advertisement version`, IPv6 entry addresses
  beside the IPv4 one, an entry with no `Version` block, `Platform: cisco
  C9300-24UX` and `cisco C9500-40X`, `TwoGigabitEthernet1/0/13`.
- Interface names and their short forms: Cisco's "Troubleshoot Port Flaps
  on Catalyst 9000 Series Switches"
  (https://www.cisco.com/c/en/us/support/docs/switches/catalyst-9500-series-switches/218397-troubleshoot-port-flaps-on-catalyst-9000.html):
  `Tw2/0/10` (TwoGigabitEthernet), `Twe1/0/1` for `TwentyFiveGigE1/0/1`,
  `Hu1/0/25` (HundredGigE).
- The Catalyst 9800 banner, `Cisco IOS Software [Cupertino], C9800 Software
  (C9800_IOSXE-K9), Version 17.9.4a`: not from a public sample; it is
  the shape of the 9800-CL's banner, which was met in a real capture
  (`Cisco IOS Software [IOSXE], C9800-CL Software (C9800-CL-K9_IOSXE)`,
  `../../fixtures/cumulus5/lldpcli_show_neighbors_details.txt`), with the appliance's
  image name.
- `Port Description` holding the interface's configured description rather
  than its name: https://networklessons.com/system-management/link-layer-discovery-protocol-lldp
  ("it also sends interface descriptions").

Both engines are held to reading the same facts from these: the classic
crawler in `src/cdp.rs`, `src/lldp.rs` and `src/crawl.rs`, the collector
through the ntc templates in
`crates/corelens-topology/tests/catalyst_9000.rs`.

The layouts above are rewritten here with invented names, addresses and
MACs. The genieparser outputs they follow are published by Cisco under the
Apache License 2.0 (https://www.apache.org/licenses/LICENSE-2.0); the
ntc-templates captures under the same licence, vendored whole with their
LICENSE and NOTICE in resources/templates.
