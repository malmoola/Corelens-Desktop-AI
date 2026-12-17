# ASAv 9.24(1) failover pair

Captured from a virtual ASAv 9.24(1) (`asav9241-smp-k8.bin`) active/standby
failover pair in a lab, anonymised: the host name, the addresses (management
in 192.0.2.0/24, outside in 198.51.100.0/24), the serial numbers and the MAC
addresses are replaced, keeping their layout; the objects, access lists and
NAT rules are the lab's own invented configuration. Each reply is exactly as
the Rust session engine read it.

- `show-version.txt`, `show-inventory.txt`: the active unit
- `show-failover-active.txt`, `show-failover-standby.txt`: `show failover`
  on each unit of the pair
- `show-nat.txt`, `show-nat-detail.txt`: with the ASA's implicit section 0
  (its own rules for traffic to the management interface)
- `show-running-config-access-list.txt`,
  `show-running-config-access-group.txt`, `show-nameif.txt`

The readers in `src/readers/asa.rs` are tested on them.
