# Diagnose fixtures

One folder per platform, `healthy/` and `broken/`, one file per playbook
command id. Every check of that platform's playbook must find nothing in
`healthy/` and fire on `broken/` (a command with no broken file reads the
healthy one); `crates/corelens-diagnose/tests/playbooks.rs` holds that.
Where two checks cannot both fire on one device, a platform has further
broken folders beside `broken/`, read the same way, and a check may fire
on any of them. `fortinet/old-drops/` is sessions dropped for memory long
ago (a large total over a long uptime, reported as since boot, not as a
problem now); `fortinet/near-red/` is memory above the conserve-mode green
threshold while conserve mode is off; `fortinet/ha-lost/` is an HA unit
whose secondary has left the cluster; `null-route/` (IOS, NX-OS, Junos,
FortiOS, AOS-CX) is a path whose route to the far end is a null route; the
FortiOS one is from Fortinet's technical tip on blackhole routes, the AOS-CX
one from the `show ip route` examples of its IP Routing Guide. No Palo Alto
document found prints what `test routing fib-lookup` says of a discard route,
so PAN-OS has no such check. `fortinet/broken/ha.txt` and
`fortinet/ha-lost/ha.txt` are in FortiOS 7.4's layout (group name and id,
checksum dumps, a health status over several lines), written from
Fortinet's "Check HA synchronization status" guide for 7.4;
`fortinet/healthy/ha.txt` is in the 6.4 to 7.2 layout.

These outputs are reconstructed from the vendors' command references and
from the shapes of the ntc-templates test captures vendored under
`resources/templates/tests/` — they are not captures from a device. Names,
serials and addresses are invented (documentation ranges, `FAKE…`
serials). When a capture from a real device replaces one, its folder's
playbook can move from `verified: docs` to `verified: lab`.

`cisco_asa/healthy/` but its VPN files (`tunnel_groups`, `ikev1_sa`,
`ikev2_sa`) was captured from a virtual ASAv 9.24(1) in a lab, anonymised
(host name, addresses, serial numbers replaced).

The API playbooks' folders (`meraki`, `cisco_fmc`, `cisco_ise`) hold what
Corelens's own readers make of each API answer: one JSON object per line
for the Meraki Dashboard, one tab-separated line per row for an FMC and
ISE. They are written from the Dashboard API v1, FMC REST API and ISE
MnT/ERS documentation, with invented values.

The Catalyst 9800 access point and WLAN lists, the ASA's interface brief,
tunnel groups and IKE security associations, FortiOS's conserve-mode, top-mem and
SD-WAN health-check outputs and Junos's ethernet-switching interfaces are
written the same way, from those platforms' command references and, where
one exists, the ntc-templates test capture of the same command. So is
NX-OS's port-channel summary (`cisco_nxos/healthy/port_channels.txt`). The MAC
address tables (`mac_table.txt`) and IOS's per-port spanning tree
(`cisco_ios/healthy/stp_ports.txt`, the same command as `stp_detail`) are in
the shapes of the ntc-templates test captures and Cisco's command reference.
