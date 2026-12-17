# Cisco access point through an AireOS controller

Reconstructed from Cisco's documentation, not captured from a controller.
Each file is what Corelens's reader makes of one controller answer about
one access point (`src-tauri/src/diagnose/wlc.rs`): one tab-separated line
per access point or radio. The answers it reads are laid out as the Cisco
Wireless Controller Command Reference, Release 8.10, shows them
(`show ap summary`, `show ap config general <ap>`,
`show ap auto-rf {802.11a|802.11b} <ap>`,
`show advanced {802.11a|802.11b} summary`) and as the ntc-templates
captures of `show ap summary` are. Names, serials and addresses are
invented (documentation ranges). When a capture from a controller replaces
them, the playbook can move from `verified: docs` to `verified: lab`.
