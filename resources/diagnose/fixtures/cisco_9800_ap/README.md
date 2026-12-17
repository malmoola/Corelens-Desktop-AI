# Cisco access point through a Catalyst 9800

Reconstructed from Cisco's documentation, not captured from a controller.
Each file is what Corelens's reader makes of one controller answer about
one access point (`src-tauri/src/diagnose/wlc.rs`): one tab-separated line
per access point or radio. The answers it reads are laid out as the Cisco
Catalyst 9800 Series Wireless Controller Command Reference shows them
(`show ap summary`, `show ap name <ap> config general`,
`show ap name <ap> auto-rf dot11 {5ghz|24ghz}`,
`show ap dot11 {5ghz|24ghz} summary`, the last as in the 9800
Configuration Guide 17.9 and 17.17 examples) and as the ntc-templates
captures of `show ap summary` are. Names, serials and addresses are
invented (documentation ranges). When a capture from a controller replaces
them, the playbook can move from `verified: docs` to `verified: lab`.
