# AOS-CX 10.16, virtual

Captured from a virtual AOS-CX switch, Virtual.10.16.1006, in a lab,
anonymised: host names, serial numbers and MAC addresses are invented with
the layout kept, and the management addresses are documentation addresses.

`aoscx1016_a` and `aoscx1016_b` share lag1 (LACP) on 1/1/1-2; the first
has 1/1/3 to the IOL switch in `iol1718_l2_b`, which sends a system
description of four lines. MSTP, the first switch the root of MST0. Each
file is the reply to the command its name spells.

The readers in `crates/corelens-collect/src/readers/aoscx.rs` are tested on
them, and the session conformance suite has both session engines read each
one as the AOS-CX catalog's step for its command.
