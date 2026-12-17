# ASAv 9.24(1) failover pair

Captured from a virtual ASAv 9.24(1) (`asav9241-smp-k8.bin`) active/standby
failover pair in a lab, anonymised: the host name, the addresses (management
in 192.0.2.0/24, outside in 198.51.100.0/24), the serial numbers and the MAC
addresses are replaced, keeping their layout; the objects, access lists and
NAT rules are the lab's own invented configuration. Each reply is exactly as
the Rust session engine read it.

Every file here is the active unit's reply to the command its name spells;
`../asav924_standby/show_failover.txt` is the standby's `show failover`.
`show_nat.txt` and `show_nat_detail.txt` hold the ASA's implicit section 0
(its own rules for traffic to the management interface).

The readers in `crates/corelens-collect/src/readers/asa.rs` are tested on
them, and the session conformance suite has both session engines read each
one as the ASA catalog's step for its command.
