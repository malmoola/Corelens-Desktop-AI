# Simulated networks

Each folder is a network the simulator (`corelens-sim`) serves: every device
an SSH server on its own loopback address, answering from recorded text.
They are the test bed for discovery, Diagnose, the AI's investigations and
the change pipeline. Nothing here is a real network.

## Layout

```
<network>/network.yaml           the devices, their addresses, the login
<network>/<device>/<command>.txt  one reply per command
<network>/scenarios/<fault>.yaml  a fault laid over the network
<network>/effects/<name>.yaml     what configuration lines typed on a device change
```

A reply file is named after its command the way a support capture names
it: lowercase letters and digits, anything else a hyphen, with or without a
`NNN-` sequence prefix (`004-show-ip-arp.txt`, `show-ip-arp.txt` and
`show ip arp.txt` all answer `show ip arp`). A capture folder written by
"Keep a diagnostic of this run" or by `lab_run` can therefore be served as
it is, once a `network.yaml` sits beside it.

A command with a filter (`show running-config | include mtu`) is answered
from its own file if there is one, otherwise from the unfiltered reply with
`include`, `exclude`, `begin` or `section` applied. A command with no reply
gets the platform's own refusal (`% Invalid input detected at '^' marker.`).

## network.yaml

```yaml
name: campus
description: what the network is
source: authored          # or `captured`, for a real device's reduced output
login: {username: sim, password: not-a-real-password, enable: not-a-real-enable}
devices:
  - name: CORE-1           # the prompt's name
    address: 127.31.1.1    # where it answers: a loopback address, unique
    mgmt: 10.255.1.1       # its management address in the recorded text
    platform: cisco_ios    # cisco_ios, cisco_nxos, cisco_asa, cisco_ftd,
                           # fortios, panos, arista_eos, junos, aoscx,
                           # aoss, cisco_iosxr, cisco_s300, cisco_viptela,
                           # cisco_wlc_aireos, mikrotik_routeros,
                           # ubiquiti_edgeos, vyos, cumulus, cumulus_nvue,
                           # sonic, onyx, dell_os10, linux;
                           # and those in "Platforms added from
                           # documentation"
    # optional: dir, privileged (false: `enable` needed), login, banner,
    # prompt_user, aliases {"show run": "show running-config"}, page_lines,
    # login_banner, banner_accept, contexts, transport, os_hint
```

## Telnet and hops

`transport: telnet` makes a device answer telnet instead of SSH, on the
network's same port: a `Username:` and `Password:` asked in the shell, then
the same console. An SSH client that connects to it is hung up on.
`transport: both` answers either, told apart by what the client sends
first (an SSH client its version line at once, a telnet client nothing).
`Simulator::telnet_logins()` says what each telnet connection was given:
the user name, whether a password was typed (never what), and whether the
login was accepted. `Simulator::ssh_logins()` names the device of every
SSH password offered.

Every device's own `ssh` reaches the network's other devices that are up,
as an engineer at its prompt would: `ssh -l user host` or `ssh user@host`
(FortiOS: `execute ssh user@host`) asks for the far device's password,
without echoing it, and lands at its prompt; `exit` there comes back. An
address nobody answers on is `% Connection timed out`, a device that
answers only telnet `% Connection refused`. The far device's commands are
in the journal under its own name.

`mgmt` matters: every reply of every device has each device's `mgmt`
address rewritten to its `address`, so a CDP or LLDP entry, an ARP entry or
a route that names a neighbour's management address names an address the
simulator answers on, and a crawl follows it.

The devices of one network answer in one /24, `127.62.1.0/24` for the
multivendor campus, and that is the range to give a run. A smaller one that
seems to hold them may not: `127.62.1.0/29` ends at `.7`, which is its
broadcast address and is not swept, and FSW-1 answers there.

## What the simulator cannot show

Each device's management address is rewritten, in every reply, to the
loopback address it answers on, so a crawl can reach it. The management
subnet itself is not rewritten (not every network keeps the last octet),
so an address on the management VLAN no longer falls inside its connected
route there, and a layer-3 adjacency over that VLAN is not seen. A device
whose only routed interface is its management VLAN (a 9800 switching its
clients centrally) has no adjacency in the simulator that it would have on
a real network.

## Paging

`page_lines: N` on a device makes its console stop every N lines at its
platform's pager marker and wait for a key (space: a page, Enter: a line,
`q`: stop). Each platform has its own marker and wipes it its own way once
the key is pressed:

| Platform | Marker | Wiped by | Turned off by |
|---|---|---|---|
| cisco_ios, arista_eos, cisco_iosxr | ` --More-- ` | backspaces over it | `terminal length 0` |
| cisco_nxos | `--More--` in reverse video | an erase-line code | `terminal length 0` |
| cisco_asa, cisco_ftd | `<--- More --->` | spaces between carriage returns | `terminal pager 0` |
| cisco_s300 | `More: <space>,  Quit: q or CTRL+Z, One line: <return> ` | spaces between carriage returns | `terminal datadump` |
| cisco_viptela | `--More--` | spaces between carriage returns | `paginate false` |
| cisco_wlc_aireos | `--More-- or (q)uit` | spaces between carriage returns | `config paging disable` |
| fortios | `--More-- ` | spaces between carriage returns | `config system console` / `set output standard` |
| panos | `lines 1-24 ` (less) | an erase-line code | `set cli pager off` |
| junos | `---(more 40%)---` | spaces between carriage returns | `set cli screen-length 0` |
| aoscx, aoss | `-- MORE --, next page: Space, next line: Enter, quit: Control-C` | an erase-line code | `no page` |
| hpe_comware | `  ---- More ----` | the cursor moved back over it, spaces, back again | `screen-length disable` |
| huawei_vrp | `  ---- More ----` | the cursor moved back over it, spaces, back again | `screen-length 0 temporary` |
| ruckus_icx | `--More--, next page: Space, next line: Return key, quit: Control-c` | spaces between carriage returns | `skip-page-display` |
| extreme_exos | `Press <SPACE> to continue or <Q> to quit:` | spaces between carriage returns | `disable clipaging` |
| aruba_os | `--More-- (q) quit (u) pageup (/) search (n) repeat` | spaces between carriage returns | `no paging` (enable mode only) |
| fortiswitch | `--More-- ` | spaces between carriage returns | none read-only: each marker is answered |

A length other than 0 pages at that length, for that session only. On
FortiOS paging is the console's configuration, so turning it off is a
configuration change and is kept among the lines a session typed; a
reading session answers each marker instead. The markers are written from
each vendor's documentation and the patterns netmiko and scrapli match, not
from a device.

`Network::paging_on()` (and `corelens-sim <network> --paging`) makes every
device page at its platform's default of 24 lines where the network sets no
length of its own; a FortiGate is left as its network has it, because its
own replies say whether its console pages.

## Banners

`login_banner` is sent with the SSH handshake, before the login (as `banner
login` or a pre-login banner reaches an SSH client). `banner` is printed
after the login, before the first prompt. `banner_accept: true` (FortiOS
and FortiSwitchOS only) follows the banner with `(Press 'a' to accept):`: the prompt comes
once `a` is pressed, and any other key ends the session.

## FTD and EOS

`site-ftd-eos` is the one network with an FTD and an Arista switch. The FTD
(`cisco_ftd`) greets with a bare `>` and answers the ASA's show commands
from its LINA; the ASA catalog recognises it and opens it with its FTD
session. The EOS switch (`arista_eos`) answers each catalog command's `|
json` form from its own file (`show-version-json.txt`) and its text form
where the catalog reads text.

## Platforms built from vendor documentation

`office-mixed` holds the platforms added so the session engine could be
checked on each OS, one device each, every one written from
its vendor's CLI guides and nothing else (each platform's module in
`src/platform/` names its documents):

| Platform | Device | Prompt | Refusal |
|---|---|---|---|
| aoscx | CX-CORE-1, an AOS-CX 6300M | `CX-CORE-1#` | `Invalid input: <word>` |
| aoss | SW-ACC-1, an ArubaOS-Switch 2930F | `SW-ACC-1# ` | `Invalid input: <word>` |
| cisco_iosxr | XR-PE-1, an ASR 9006 | `RP/0/RSP0/CPU0:XR-PE-1#` | `% Invalid input detected at '^' marker.` |
| cisco_s300 | SG-ACC-2, an SG300-28 | `SG-ACC-2>`, `SG-ACC-2#` after `enable` | `% Unrecognized command` |
| cisco_viptela | VEDGE-1, a vEdge 2000 | `VEDGE-1# ` | a caret, then `syntax error: unknown argument` |
| cisco_wlc_aireos | WLC-1, an AIR-CT3504 | `(WLC-1) >` | `Incorrect Usage. Use the '?' or <TAB> key to list commands.` |

That the session engine reads these says it reads what the documents
describe; it is no evidence about the hardware, and each catalog's session stays
`session_verified: unverified`.

The AOS-S switch holds its banner on "Press any key to continue" until a
key arrives, and its `logout` asks "Do you want to log out [y/n]?" (after
"Do you want to save current configuration [y/n/^C]?" where configuration
was typed), each answered by one key with no Enter.

The AireOS controller asks for the user and the password again in the
shell, after `(Cisco Controller)`, so the pass that recognises a device
never reaches its prompt: `os_hint: cisco_wlc_aireos` on the device names
the catalog a collection opens it with, as a collection plan does. Its
`logout` asks whether to save first where configuration was typed.

## Contexts

`contexts: [name, ...]` gives an ASA its security contexts, a FortiGate its
VDOMs and a Palo Alto its virtual systems. The replies inside a context are
in `<device dir>/<context>/`, named as at the top; a command with no reply
there is answered as at the top. FortiOS's `global` scope reads
`<device dir>/global/` the same way when it exists.

| Platform | Entered by | Left by | Prompt inside |
|---|---|---|---|
| cisco_asa | `changeto context <name>` | `changeto system` | `FW-1/CUST-A#` |
| fortios | `config vdom`, `edit <name>` (or `config global`) | `end` | `FGT-1 (CUST-A) # ` |
| panos | `set system setting target-vsys <name>` | `set system setting target-vsys none` | `admin@PA-1(vsys2)> ` |

A name the device does not have is refused, and a device with no contexts
has no `changeto` or `target-vsys`. A scenario's overrides change the
replies at the top only. `firewall-contexts` is the network that uses them.

## Platforms added from documentation

Each platform after the first eight is a module of its own under
`src/platform/`, built from its vendor's public documentation (named in the
module's doc comment), never from a device: what it shows a session is no
evidence about hardware, and its catalog's `session_verified` stays
`unverified`. `office-mixed` (above) carries six of them; `multivendor-campus`
carries those below, which answer through the `Dialect` trait in
`src/platform/dialect.rs`.

| Platform | Prompt | Leaves with | Refuses with |
|---|---|---|---|
| hpe_comware | `<SW>` in user view, `[SW]` after `system-view` | `quit` (a view up, or out of user view), `return` | `% Unrecognized command found at '^' position.` |
| huawei_vrp | `<SW>` in user view, `[SW]` after `system-view` | `quit` (a view up, or out of user view), `return` | `Error: Unrecognized command found at '^' position.` |
| ruckus_icx | `SSH@SW>`, `SSH@SW#` after `enable`, `SSH@SW(config)#` | `exit` (a mode back, or out of user EXEC) | `Invalid input -> <command>` |
| extreme_exos | `SW.N # `, N the number of the next command | `exit`, `logout`, `quit` | `%% Invalid input detected at '^' marker.` |
| aruba_os | `(SW) >`, `(SW) #` after `enable`, `(SW) (config) #` | `exit` (out of configuration, or the session), `disable` | `% Invalid input detected at '^' marker.` |
| fortiswitch | `SW # `, `SW (object) # ` inside `config` | `end` (out of configuration), `exit` | `Unknown action 0` |

## The answer key

`truth.yaml` lists every cable between the network's simulated devices,
each end as device and full port name, a bundle as its member cables. It
comes from the generator's model and the plan, never from a discovery.
`discovery_is_scored_against_every_network_s_answer_key` collects each
network through the catalog's parsers, builds the topology, and counts the
devices that are one node, the cables linked, the cables with both ports
right, and the links no cable makes; each network is held to a floor.

## Scenarios

```yaml
name: vlan-missing-on-trunk
fault: VLAN 30 is not allowed on DIST-1's trunk to ACC-3
symptom: users on the third floor cannot reach the ERP server
expect:                       # the answer key a diagnosis is scored against
  cause: vlan-missing-on-trunk
  devices: [DIST-1]
  subject: Gi1/0/3
  evidence: ["DIST-1: show interfaces trunk"]
overrides:
  - device: DIST-1
    command: show interfaces trunk
    replace: [{from: "10,20,30,99", to: "10,20,99"}]   # or text:, file:, remove: true
  - {device: ACC-3, down: true}                        # nothing answers
  - {device: ACC-2, refuse_login: true}                # every login refused
```

A scenario changes only what it names; every other reply is the healthy
network's. A fault must be visible in what a device says. When it shows on
both ends of a link (a native VLAN mismatch, an MTU mismatch, an adjacency
stuck), both ends are overridden.

## Effects

A scenario is a fault that is there from the start; an effect is what a
change does when it is typed. Each file under `effects/` names the lines
that set it off, the replies they change and what takes it back:

```yaml
name: acc-1-user-port-shut
description: A user port on ACC-1 shut by hand
when:                          # typed on this device, in this order
  device: ACC-1
  lines: [interface GigabitEthernet1/0/3, shutdown]
moves:                         # the facts it moves, per device and table
  - {device: ACC-1, table: interface, keys: [GigabitEthernet1/0/3, Gi1/0/3], kind: predicted}
overrides:                     # a scenario's shape, for any device
  - device: ACC-1
    command: show interfaces status
    replace: [{from: "Gi1/0/3      USER-PORT          connected ", to: "Gi1/0/3      USER-PORT          disabled  "}]
  - device: ACC-1
    command: show running-config   # the configuration with the lines in it
    replace: [{from: "…", to: "…"}]
undone_by:                     # or `undone_by: configure_replace`
  lines: [interface GigabitEthernet1/0/3, no shutdown]
alongside:                     # optional: replies that hold only while
  - with: [other-effect]       # another effect is in force too,
    overrides: [...]
  - without: [other-effect]    # or is not
    overrides: [...]
```

Lines are compared with whitespace and case normalised. The first line
opens the context and the rest follow it there; other lines of the same
context may stand between them, and another context's line, `exit` or
`end` breaks the match. An effect applies the moment its last line is
typed, in any session, and from then on every session of every device is
answered from it before the recorded reply, the management addresses
rewritten as everywhere else. A reply depends only on which effects are
in force, never on the order they were set off: a reply an effect brings
whole is laid first (one brought `with` another effect over one brought
without it), then every replace, in the order the effect files are named,
those `with` another effect last. `alongside` is for two effects that
answer together otherwise than either alone, as a count both change or a
route that only one of them leaves in place.

The simulated IOS devices answer the commands a change runs around its
lines: `copy running-config flash:<file>` (asking for the destination file
name) keeps which of the device's effects are in force, and
`configure replace flash:<file> [force]` (without `force`, asking first)
puts exactly those back, whatever undoes the effect otherwise.
`show archive config rollback timer` answers that the archive is not
enabled, since no simulated device configures one.

Each override must name a reply the device has (or bring its own with
`text:` or `file:`, relative to `effects/`), and each `from` must be in it
over the healthy network, with every combination of the other effects that
edit the same reply in force, laid in either order; two replies brought
whole at once must be told apart with `with`. The simulator refuses to
start with an effect that does not fit. Under a scenario, an effect that
brings whole a reply the scenario changed, or does not find its text in the
scenario's, would answer from the healthy network where the scenario says
otherwise: it is left out, its lines change nothing, and the simulator
says so when it starts.

`moves` lists the facts the effect moves: per device and collection table
(`interface`, `neighbor`, `routing_neighbor`, `route`, `fib`, `arp`,
`fhrp`, `trunk`, `stp`, `mac_table`, …), each fact by its key in that
table as two runs' facts are compared
(`corelens_topology::diff::facts_of`: a route as `prefix length`, an
interface under each name a command prints it by), and each marked `predicted` (what working out the change's reach
accounts for), `unpredicted` (it moves, but only a fuller computation or
the device's housekeeping says so: an equal-cost path narrowed further
away, an ARP entry cleared, a MAC address relearnt) or `regression`
(nothing in the change reaches it). Every effect lists at least one, only
on devices whose replies it changes, and the tests read each effect's
replies through the catalog to hold that the facts that move are exactly
the ones listed.

The campus has four:

- `acc-1-user-port-shut`: a user port on ACC-1 shut.
- `dist-1-uplink-shut`: DIST-1's routed uplink to CORE-1 shut. Both ends go
  down, the adjacency and the CDP and LLDP neighbours across the link go,
  the /31 is withdrawn from all four routers in area 0, and every route is
  what OSPF computes with the costs as drawn (4 a 25G link, 1 the 100G link
  between the cores, 1 a loopback, 100 an SVI). Routing tables, CEF and the
  route summary are brought whole, the rest edited in place, so it is left
  out under a scenario that changes any of those.
- `dist-1-uplink-shut-core-1-svi-down`: the regression case. The same
  change with the port's description restated after `shutdown` also takes
  CORE-1's Vlan100 down, which nothing typed reaches. Its lines set off
  `dist-1-uplink-shut` first and it is laid over it; only `configure
  replace` takes it back. The uplink's own `no shutdown` brings the link
  back and leaves the SVI down, and the routes are then those of the SVI
  down alone (`alongside`).
- `dist-1-po13-vlan-30-removed`: VLAN 30 removed from DIST-1's Po13 to
  ACC-3, answered with the `vlan-missing-on-trunk` scenario's replies
  (`file: ../scenarios/…`).

## Writing a network

- **Invented values only.** Names like `CORE-1`; serials `FAKE…`; addresses
  from RFC 1918 and the documentation ranges (192.0.2.0/24, 198.51.100.0/24,
  203.0.113.0/24, 2001:db8::/32); MACs with the locally administered bit
  (`02:…`). Never a customer's name, address, hostname, interface
  description or procedure.
- **Consistent across devices.** Both ends of a link agree on ports and
  addresses; ARP and MAC tables agree with where hosts are; routes agree
  with the topology; HSRP/VRRP active and standby agree; a neighbour seen
  over CDP sees the other back.
- **In the device's own format.** Use the vendored samples under
  `resources/templates/tests/<platform>/<command>/` as the layout, and
  check the result parses: `cargo run -p corelens-path --example lab_run`
  against the served network (below) reports, per device, the commands
  sent, how many answered and how many rows they gave; the replies it
  stores show what the parsers made of them.
- Write replies for the commands the engines send: the platform's catalog
  (`resources/catalog/<os>.yaml`), the Diagnose playbook
  (`resources/diagnose/<platform>.yaml`) and the crawl. A command a device
  would answer with nothing (a feature not configured) gets an empty file
  only where the real platform prints nothing; otherwise leave it out.

## Serving one by hand

```
cargo run -p corelens-sim -- crates/corelens-sim/networks/campus --port 2222 [--scenario <name>] [--paging]
cargo run -p corelens-sim -- crates/corelens-sim/networks/campus --list

CORELENS_LAB_SSH_PORT=2222 CORELENS_LAB_PASSWORD=not-a-real-password \
  cargo run -p corelens-path --example lab_run -- --user sim --out /tmp/campus-run 127.31.1.1 …
```

All of 127.0.0.0/8 answers on Linux and Windows. macOS answers only on
127.0.0.1 unless aliases are added (`sudo ifconfig lo0 alias 127.31.1.2`).
