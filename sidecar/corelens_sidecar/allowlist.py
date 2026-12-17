"""
The read-only allowlist, applied a second time here, after Rust has
already applied it: defence in depth, and the audit trail when something
that should never reach the sidecar does. Same rule and the same reason
strings as scripts/allowlist.mjs and crates/corelens-catalog; the shared
fixture resources/catalog/allowlist-cases.json pins all three. A `;` is
refused outright, since some platforms run what follows it as a second
command; a verb is matched whole, never expanded from an abbreviation, and
must be followed by a space or the end, so `showx` or `getall` is not a read.
`test` passes only for the simulations in TEST_SIMULATIONS, and `display
diagnostic-information` not at all.
`/.* print` is read as RouterOS's shape, a menu path of plain words and
then `print` as a word; a `[` (which RouterOS runs as a command), a write
verb in the menu path and `print file=` are refused. A pipe into `find`,
`sort` or `uniq` may not use the options that write a file or run a program.
FortiOS's `diagnose` is not only a read (`diagnose sys kill`, `diagnose sys
session clear`, `diagnose vpn tunnel up`, `diagnose debug`, `diagnose
sniffer`), so a `diagnose` command is refused when a word before its first
pipe, or a part of a hyphenated word, is one of DIAGNOSE_ACTS.
"""
import re

VERB = re.compile(r"^((show|get|display|dis|diagnose|execute (traceroute|ping)|test|ping|traceroute)( |$)|/[A-Za-z0-9_/-]+( [A-Za-z0-9_/-]+)* print( |$))")

# Read-only commands the spec lists that its own regex does not reach. Literal prefixes.
LITERALS = (
    "execute switch-controller get-conn-status",
    "execute traceroute-options source",
    "execute dhcp lease-list",
    "packet-tracer input",
    "ip -j ", "ip -4 ", "ip -6 ", "ip addr", "ip route", "ip neigh", "ip link", "ip vrf",
    "bridge -j fdb show", "bridge fdb show",
    "lldpcli show ", "lldpctl",
    "esxcli network nic list", "esxcli network vswitch standard list", "vim-cmd hostsvc/net/query_networkhint",
    "Get-NetIPConfiguration", "Get-NetRoute", "Get-NetNeighbor",
    # The JSON forms of the ESXi and Windows reads.
    "esxcli --formatter=json system version get",
    "esxcli --formatter=json system hostname get",
    "esxcli --formatter=json network nic list",
    "esxcli --formatter=json network ip interface ipv4 get",
    "esxcli --formatter=json network ip route ipv4 list",
    "esxcli --formatter=json network ip neighbor list",
    "Get-NetAdapter",
    "Get-NetIPAddress",
    "net show ", "nv show ",
    "pveversion", "qm list", "pct list",
    # UniFi switches, in their BusyBox shell; system.cfg only for its port and VLAN lines.
    "mca-cli-op info", "mca-dump", "swctrl mac show", "swctrl lldp show", "swctrl poe show", "grep -e ^switch.port. -e ^switch.vlan. /tmp/system.cfg",
)

FORBIDDEN = frozenset(
    "config configure conf write wr commit reload reboot factoryreset factory-reset delete del clear erase copy set "
    "request install format no debug undebug shutdown halt rm sudo su kill system-view edit load rollback restore upgrade run do vsh".split()
)

# Pipe targets that only filter what comes back.
FILTERS = frozenset(
    "include inc i exclude exc e begin b section sec count c json json-pretty xml display no-more match except find "
    "last grep head tail ConvertTo-Json format-json utility trim refresh sort uniq wc nomore".split()
)


# A literal is a prefix, so its command's words are checked too —
# `ip link` must not let `ip link set …` through.
WRITE_WORDS = frozenset(("add", "del", "delete", "set", "change", "replace", "flush", "append", "prepend", "exec", "save", "restore", "update", "configure", "unconfigure", "pause", "resume", "restart", "reset", "shutdown", "destroy", "remove", "start", "stop", "create", "migrate"))

# Words that make a `diagnose` command act on the device or the console
# rather than read it, matched whole or as a part of a hyphenated word.
# `filter` sets the session filter that `clear` acts on; `up` and `down`
# bring a tunnel up or down; `test` runs a daemon's test menu, which can
# restart it, or writes test log messages; `recalculate` recomputes the
# HA checksums.
DIAGNOSE_ACTS = frozenset((
    "kill", "clear", "reset", "restart", "reboot", "delete", "purge", "flush", "set", "unset",
    "enable", "disable", "sniffer", "debug", "filter", "add", "up", "down", "test", "recalculate",
))

# The `test` commands that only simulate: PAN-OS's route lookup and its
# policy matches, which evaluate a flow against the rules and change
# nothing (PAN-OS CLI Quick Start, "Test Policy Matches"). Any other `test`
# acts: IOS `test crash` and `test cable-diagnostics tdr`, PAN-OS `test vpn
# ike-sa` and `test vpn ipsec-sa`, which start a negotiation, and `test
# authentication`, which logs in to a server. Matched whole words from the
# second word on.
TEST_SIMULATIONS = (
    ("routing", "fib-lookup"),
    ("security-policy-match",),
    ("nat-policy-match",),
    ("pbf-policy-match",),
    ("decryption-policy-match",),
    ("authentication-policy-match",),
)

# Comware's and VRP's `display diagnostic-information` saves an archive to
# flash when given a file name, and Comware's asks whether to save when
# given none. Refused in every form, abbreviated to `diag` or more.
DIAGNOSTIC_INFORMATION = "diagnostic-information"

# Shell operators — a second command, a background one, a
# substitution or a redirection. `|` is a pipe and is checked apart.
SHELL = ("&&", "||", "&", "`", "$(", ">", "<")

# `find`'s actions that delete, run a program or write a file.
FIND_WRITES = frozenset(("-delete", "-exec", "-execdir", "-ok", "-okdir", "-fprint", "-fprint0", "-fprintf", "-fls"))


def pipe_writes(target, args) -> bool:
    """Whether a pipe stage into find, sort or uniq would write a file or run a
    program: find's actions, sort -o FILE (alone or among other short options),
    --output and --compress-program, and uniq's output file. A number is an
    option's value, as in `uniq -f 2`."""
    if target == "find":
        return any(a in FIND_WRITES for a in args)
    if target == "sort":
        return any(
            a.startswith("--output") or a.startswith("--compress-program") or (a.startswith("-") and not a.startswith("--") and "o" in a)
            for a in args
        )
    if target == "uniq":
        return any(not a.startswith("-") and not (a.isascii() and a.isdigit()) for a in args)
    return False


def verdict(command) -> str:
    """'ok', or the reason the command is refused."""
    if not isinstance(command, str):
        return "not a string"
    if "\r" in command or "\n" in command:
        return "carries a newline"
    trimmed = command.strip()
    if not trimmed:
        return "empty"
    # A second command after the first, which some platforms run.
    if ";" in trimmed:
        return 'carries a ";"'
    # What a shell would run as a second command, or write to a file.
    if any(op in trimmed for op in SHELL):
        return "carries a shell operator"
    literal = any(trimmed.startswith(l) for l in LITERALS)
    if not literal and not VERB.match(trimmed):
        return "first word is not a read verb"
    words = trimmed.split()
    first = words[0].lower()
    if first.startswith("/"):
        first = first[1:]
    if first in FORBIDDEN and not literal:
        return f'forbidden verb "{first}"'
    if literal:
        hit = next((w.lower() for w in words if w.lower() in WRITE_WORDS), None)
        if hit:
            return f'"{hit}" changes the device'
    if first == "test" and not literal:
        rest = words[1:]
        if not any(tuple(rest[: len(sim)]) == sim for sim in TEST_SIMULATIONS):
            return '"test" only runs a lookup or a policy match'
    if first in ("display", "dis") and not literal:
        second = words[1].lower() if len(words) > 1 else ""
        if len(second) >= 4 and DIAGNOSTIC_INFORMATION.startswith(second):
            return '"display diagnostic-information" can write an archive to flash'
    if first == "diagnose":
        head = trimmed.split("|")[0].lower()
        hit = next((part for word in head.split() for part in word.split("-") if part in DIAGNOSE_ACTS), None)
        if hit:
            return f'"{hit}" in a diagnose command acts on the device'
    if not literal and trimmed.startswith("/"):
        # RouterOS runs what is between brackets as a command of its own.
        if "[" in trimmed:
            return 'carries a "["'
        at = words.index("print") if "print" in words else len(words)
        for w in (part.lower() for word in words[:at] for part in word.split("/")):
            if w in WRITE_WORDS or w in FORBIDDEN:
                return f'"{w}" changes the device'
        if any(w.lower().startswith("file=") for w in words[at:]):
            return '"file=" writes a file on the device'
    for pipe in trimmed.split("|")[1:]:
        words = pipe.strip().split()
        target = words[0] if words else ""
        # `show run | include ^ip route |^router ` — a regex alternation inside an include, not a new pipe.
        if target == "" or target.startswith("^") or target.startswith("["):
            continue
        if target not in FILTERS:
            return f'pipe target "{target}" is not a filter'
        if pipe_writes(target, words[1:]):
            return f'pipe into "{target}" writes a file or runs a command'
    return "ok"
