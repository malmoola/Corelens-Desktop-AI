# Diagnose fixtures

One folder per platform, `healthy/` and `broken/`, one file per playbook
command id. Every check of that platform's playbook must find nothing in
`healthy/` and fire on `broken/` (a command with no broken file reads the
healthy one); `crates/corelens-diagnose/tests/playbooks.rs` holds that.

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
tunnel groups and IKE security associations, FortiOS's conserve-mode and
SD-WAN health-check outputs and Junos's ethernet-switching interfaces are
written the same way, from those platforms' command references and, where
one exists, the ntc-templates test capture of the same command.
