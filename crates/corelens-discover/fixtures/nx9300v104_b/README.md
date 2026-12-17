# Nexus 9300v, NX-OS 10.4(8)

Captured from a virtual Nexus 9300v on NX-OS 10.4(8) in a lab, anonymised:
host names, serial numbers and MAC addresses are invented with the layout
kept, and the management addresses are documentation addresses.

`nx9300v104_a` and `nx9300v104_b` are the two switches of one vPC domain:
peer link Po100 on Ethernet1/1-2, vPC 10 (Po10) on Ethernet1/3 down to the
IOL switch in `iol1718_l2_a`. Each file is the reply to the command its name
spells, sent as the NX-OS catalog sends it (with `| json` where its parser
is JSON).

`crates/corelens-topology/tests/nexus_vpc_lab.rs` builds these with the two
IOL switches into one graph, and the session conformance suite has both
session engines read each file as the catalog's step for its command.
