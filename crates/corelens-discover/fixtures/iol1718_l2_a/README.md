# IOL layer-2 switch, IOS-XE 17.18

Captured from a virtual IOL layer-2 switch (x86_64_crb_linux_l2) on IOS-XE
17.18.2 in a lab, anonymised: host names, board IDs and MAC addresses are
invented with the layout kept, and the management addresses are
documentation addresses.

`iol1718_l2_a` has Port-channel1 (LACP) with one member to each switch of
the Nexus vPC pair in `nx9300v104_a` and `nx9300v104_b`, and Port-channel2
(LACP) of two members to `iol1718_l2_b`. Each file is the reply to the
command its name spells.

`crates/corelens-topology/tests/nexus_vpc_lab.rs` builds these with the
Nexus pair into one graph, and the session conformance suite has both
session engines read each file as the IOS catalog's step for its command.
