# XRv 9000, IOS XR 7.2.2

Captured from a virtual XRv 9000 on IOS XR 7.2.2 in a lab, anonymised: host
names, serial numbers and MAC addresses are invented with the layout kept,
the management addresses are documentation addresses, and the build
host's names in `show version` are replaced.

Bundle-Ether1 (LACP active) on GigabitEthernet0/0/0/0-1 to an IOL router
that runs no LACP, so the bundle is down and its members only configured;
CDP and LLDP still hear the router on both members. Each file is the reply
to the command its name spells.

The readers in `crates/corelens-collect/src/readers/iosxr.rs` are tested
on them, and the session conformance suite has both session engines read
each one as the IOS XR catalog's step for its command.
