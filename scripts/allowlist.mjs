/**
 * The read-only allowlist, as the reconciliation and the catalog tests
 * apply it. The Rust collector (`crates/corelens-catalog/src/allowlist.rs`)
 * implements the same rule; one fixture,
 * `resources/catalog/allowlist-cases.json`, holds the two to each other
 * (`src/lib/catalog.test.ts` here, the crate's own tests there).
 *
 * The spec's non-negotiable, and how it is read here:
 *
 *   commands must match
 *   ^(show|get|display|dis |diagnose|execute (traceroute|ping)|test |ping|traceroute|/.* print)
 *   and never contain config/write/commit/reload/reboot/factoryreset/delete/clear
 *
 * Read literally, "never contain config" refuses `show running-config`,
 * `show configuration | display set` and `show config running`, which the
 * same spec lists in every catalog. So the second half is read as verbs,
 * not substrings: a forbidden word is refused when it is the first token
 * of the command, and `running-config`, `configuration` and
 * `config running` after a read verb are nouns. Three things the literal
 * rule misses are added: a pipe may only feed a filter (`include`,
 * `section`, `json`, …), never `redirect`, `tee`, `append`, `save` or
 * `copy`, which write files; a command may not carry a newline; and it may
 * not carry a `;`, after which some platforms run a second command. No
 * catalog or playbook command uses one. A handful of read-only commands
 * the spec lists but its regex does not cover are allowed as literals,
 * each named below.
 *
 * A verb is matched whole: an abbreviation such as `sh` is refused, never
 * expanded, since expanding it would let more through. It is a whole word,
 * followed by a space or the end, so `showx`, `getall` and `diagnosefoo`
 * are not reads.
 *
 * `test` passes only for the simulations in TEST_SIMULATIONS, and
 * `display diagnostic-information` not at all: both are named below.
 *
 * `ping` and `traceroute` send packets from the device, so they pass only
 * in a bounded form: one target, an address or a name, and after it (or,
 * as PAN-OS writes it, before `host <target>`) only the options in
 * PING_OPTIONS and TRACEROUTE_OPTIONS, each once and within
 * PROBE_MAX_COUNT, PROBE_MAX_WAIT_S and PROBE_MAX_SIZE. A bare `ping`,
 * which asks its questions one by one, a protocol keyword in the target's
 * place, a range, a broadcast or multicast address, a sweep, a flood, a
 * record-route or source-route option, and any option not listed are
 * refused. The keywords are each vendor's, from its command reference,
 * and have not met hardware.
 *
 * `diagnose` is FortiOS's, and it is not only a read: `diagnose sys kill`,
 * `diagnose sys session clear`, `diagnose vpn tunnel up`, `diagnose sys ha
 * reset-uptime` and `diagnose test application` act on the device, and
 * `diagnose debug` and `diagnose sniffer` change what the console prints.
 * So a `diagnose` command is refused when a word before its first pipe, or
 * a part of a hyphenated word, is one of DIAGNOSE_ACTS.
 *
 * `/.* print` is read as RouterOS's own shape: a menu path of plain words
 * and then `print` as a word, so a `print` inside a quoted argument does
 * not make a write command a read. RouterOS runs whatever is between `[`
 * and `]` as a command, and `print file=` writes the listing to a file on
 * the router, so neither passes, and no word of the menu path may be a
 * write verb. A pipe into `find`, `sort` or `uniq` may filter but not use
 * the options that write a file or run a program.
 */

const VERB = /^((show|get|display|dis|diagnose|execute (traceroute|ping)|test|ping|traceroute)( |$)|\/[A-Za-z0-9_/-]+( [A-Za-z0-9_/-]+)* print( |$))/;

/** Read-only commands taken only as they stand, with nothing after them:
 *  other lines that begin as they do act on the device. */
const WHOLE = [
  'request system software info preferred', // PAN-OS: lists releases, installs none
];

/** Read-only commands the spec lists that its own regex does not reach. Literal prefixes. */
const LITERALS = [
  'execute switch-controller get-conn-status', // FortiOS, cap.fortilink
  'execute traceroute-options source', // FortiOS live-path, precedes execute traceroute
  'execute dhcp lease-list', // FortiOS, the DHCP server's leases
  'packet-tracer input', // ASA/FTD live-path: a simulation, changes nothing
  'ip -j ', 'ip -4 ', 'ip -6 ', 'ip addr', 'ip route', 'ip neigh', 'ip link', 'ip vrf', // hosts (phase 4)
  'bridge -j fdb show', 'bridge fdb show',
  'lldpcli show ', 'lldpctl',
  'net show ', 'nv show ', // Cumulus
  'pveversion', 'qm list', 'pct list', // Proxmox
  // UniFi switches, in their BusyBox shell; system.cfg only for its port and VLAN lines.
  'mca-cli-op info', 'mca-dump', 'swctrl mac show', 'swctrl lldp show', 'swctrl poe show', 'grep -e ^switch.port. -e ^switch.vlan. /tmp/system.cfg',
];

const FORBIDDEN = new Set([
  'config', 'configure', 'conf', 'write', 'wr', 'commit', 'reload', 'reboot', 'factoryreset', 'factory-reset',
  'delete', 'del', 'clear', 'erase', 'copy', 'set', 'request', 'install', 'format', 'no', 'debug', 'undebug',
  'shutdown', 'halt', 'rm', 'sudo', 'su', 'kill', 'system-view', 'edit', 'load', 'rollback', 'restore', 'upgrade',
  'run', 'do', 'vsh',
]);

/** Pipe targets that only filter what comes back. */
const FILTERS = new Set([
  'include', 'inc', 'i', 'exclude', 'exc', 'e', 'begin', 'b', 'section', 'sec', 'count', 'c', 'json', 'json-pretty', 'xml',
  'display', 'no-more', 'match', 'except', 'find', 'last', 'grep', 'head', 'tail', 'format-json',
  'utility', 'refresh', 'sort', 'uniq', 'wc', 'nomore',
]);

/**
 * 'ok', or the reason the command is refused. Every implementation returns
 * these exact strings so the shared fixture can pin them.
 */
/** A literal is a prefix, so its command's words are checked too —
 *  `ip link` must not let `ip link set …` through. */
const WRITE_WORDS = new Set(['add', 'del', 'delete', 'set', 'change', 'replace', 'flush', 'append', 'prepend', 'exec', 'save', 'restore', 'update', 'configure', 'unconfigure', 'pause', 'resume', 'restart', 'reset', 'shutdown', 'destroy', 'remove', 'start', 'stop', 'create', 'migrate']);

/** Words that make a `diagnose` command act on the device or the console
 *  rather than read it, matched whole or as a part of a hyphenated word.
 *  `filter` sets the session filter that `clear` acts on; `up` and `down`
 *  bring a tunnel up or down; `test` runs a daemon's test menu, which can
 *  restart it, or writes test log messages; `recalculate` recomputes the
 *  HA checksums. */
const DIAGNOSE_ACTS = new Set(['kill', 'clear', 'reset', 'restart', 'reboot', 'delete', 'purge', 'flush', 'set', 'unset', 'enable', 'disable', 'sniffer', 'debug', 'filter', 'add', 'up', 'down', 'test', 'recalculate']);

/** The `test` commands that only simulate: PAN-OS's route lookup and its
 *  policy matches, which evaluate a flow against the rules and change
 *  nothing (PAN-OS CLI Quick Start, "Test Policy Matches"). Any other
 *  `test` acts: IOS `test crash` and `test cable-diagnostics tdr`, PAN-OS
 *  `test vpn ike-sa` and `test vpn ipsec-sa`, which start a negotiation,
 *  and `test authentication`, which logs in to a server. Matched whole
 *  words from the second word on. */
const TEST_SIMULATIONS = [
  ['routing', 'fib-lookup'],
  ['security-policy-match'],
  ['nat-policy-match'],
  ['pbf-policy-match'],
  ['decryption-policy-match'],
  ['authentication-policy-match'],
];

/** Comware's and VRP's `display diagnostic-information` saves an archive
 *  to flash when given a file name, and Comware's asks whether to save
 *  when given none. Refused in every form, abbreviated to `diag` or more. */
const DIAGNOSTIC_INFORMATION = 'diagnostic-information';

/** Shell operators — a second command, a background one, a
 *  substitution or a redirection. `|` is a pipe and is checked apart. */
const SHELL = ['&&', '||', '&', '`', '$(', '>', '<'];

/** `find`'s actions that delete, run a program or write a file. */
const FIND_WRITES = new Set(['-delete', '-exec', '-execdir', '-ok', '-okdir', '-fprint', '-fprint0', '-fprintf', '-fls']);

/** Characters a shell reads rather than passes on: quotes and a backslash
 *  (an option written `'-o'` or `-\o` is still that option), an expansion,
 *  a file-name pattern, a brace list and a home folder. */
const SHELL_CHARS = /['"\\$*?{~]/;

/** `sort`'s options that only say how lines are ordered, and `uniq`'s and
 *  `wc`'s that only say what is compared or counted. */
const SORT_FLAGS = 'bdfghiMnRruVz';
const UNIQ_FLAGS = 'cdDiuz';
const WC_FLAGS = 'clmwL';
const SORT_KEY = /^[0-9]+(\.[0-9]+)?[bdfghiMnRrV]*(,[0-9]+(\.[0-9]+)?[bdfghiMnRrV]*)?$/;

/** Whether every argument is a group of the short options in `flags`, or
 *  one of the options in `valued` with a value `valueOk` accepts, attached
 *  or as the next argument. No long option (the tools take any unambiguous
 *  start of one), no file name, nothing a shell would rewrite. */
function onlyOptions(args, flags, valued, valueOk) {
  let i = 0;
  while (i < args.length) {
    const a = args[i];
    i += 1;
    if (SHELL_CHARS.test(a) || !a.startsWith('-') || a.startsWith('--') || a.length < 2) return false;
    for (let at = 1; at < a.length; at += 1) {
      const c = a[at];
      if (flags.includes(c)) continue;
      if (!valued.includes(c)) return false;
      let value = a.slice(at + 1);
      if (value === '') {
        if (i >= args.length) return false;
        value = args[i];
        i += 1;
      }
      if (SHELL_CHARS.test(value) || !valueOk(c, value)) return false;
      break;
    }
  }
  return true;
}

/** Whether a pipe stage into `find`, `sort`, `uniq` or `wc` could write a
 *  file, run a program or read a file of its own. `sort`, `uniq` and `wc`
 *  are held to what is known to be harmless and not to a list of what is
 *  not: short options that order, compare or count, `sort -k` and `-t` and
 *  `uniq -f`, `-s` and `-w` with their value, and nothing else. `find` is
 *  also a platform's own filter whose argument is a pattern, so it is
 *  refused its actions however they are quoted, and anything a shell would
 *  expand into one. */
function pipeWrites(target, args) {
  if (target === 'find') {
    return args.some((a) => {
      const bare = a.replace(/['"\\]/g, '');
      return a.includes('$') || a.includes('{') || FIND_WRITES.has(bare) || (bare.startsWith('-') && /[*?[]/.test(bare));
    });
  }
  if (target === 'sort') {
    return !onlyOptions(args, SORT_FLAGS, 'kt', (option, value) => (option === 'k' ? SORT_KEY.test(value) : value.length === 1 && value.charCodeAt(0) < 128));
  }
  if (target === 'uniq') return !onlyOptions(args, UNIQ_FLAGS, 'fsw', (_, value) => /^[0-9]+$/.test(value));
  if (target === 'wc') return !onlyOptions(args, WC_FLAGS, '', () => false);
  return false;
}

/** The most echo requests a ping may send, and the most probes a
 *  traceroute may send to each hop; the longest either may wait for each
 *  reply, in seconds; the largest packet a ping may send, in bytes. */
const PROBE_MAX_COUNT = 5;
const PROBE_MAX_WAIT_S = 5;
const PROBE_MAX_SIZE = 9216;

/** A ping's options, under each platform's keyword, by what they set: IOS,
 *  EOS and ASA `repeat`, NX-OS, IOS XR, Junos and PAN-OS `count`, AOS-CX
 *  and ArubaOS-Switch `repetitions`; `size`, NX-OS `packet-size`, AOS-CX
 *  `datagram-size`, ArubaOS-Switch `data-size`; `timeout`, Junos `wait`;
 *  `vrf`, Junos `routing-instance`; `source`; Junos `interface`. Each may
 *  be set once, under whichever keyword. */
const PING_OPTIONS = new Map([
  ['repeat', 'count'], ['count', 'count'], ['repetitions', 'count'],
  ['size', 'size'], ['packet-size', 'size'], ['datagram-size', 'size'], ['data-size', 'size'],
  ['timeout', 'wait'], ['wait', 'wait'],
  ['vrf', 'vrf'], ['routing-instance', 'vrf'],
  ['source', 'source'], ['interface', 'interface'],
]);

/** A traceroute's options: IOS, IOS XR and ASA `probe`, AOS-CX and
 *  ArubaOS-Switch `probes`; `timeout`, Junos `wait`; `vrf`, Junos
 *  `routing-instance`; `source`; IOS and ASA `numeric`, Junos `no-resolve`. */
const TRACEROUTE_OPTIONS = new Map([
  ['probe', 'count'], ['probes', 'count'],
  ['timeout', 'wait'], ['wait', 'wait'],
  ['vrf', 'vrf'], ['routing-instance', 'vrf'],
  ['source', 'source'],
  ['numeric', 'numeric'], ['no-resolve', 'numeric'],
]);

/** Words a platform reads as a keyword where a target, a VRF or a source
 *  is written here: another protocol's ping, the questions of an extended
 *  one, a flood, a sweep, a recorded or a source route. Never a name, as
 *  no option keyword is. */
const NOT_A_NAME = new Set([
  'host', 'ip', 'ipv4', 'ipv6', 'inet', 'inet6', 'mpls', 'tcp', 'udp', 'icmp', 'multicast', 'broadcast', 'ethernet',
  'atm', 'sla', 'clns', 'appletalk', 'apollo', 'decnet', 'ipx', 'novell', 'vines', 'xns', 'srb', 'tag', 'pim', 'lsp',
  'overlay', 'nve', 'vxlan', 'arp', 'sweep', 'rapid', 'flood', 'record-route', 'loose-source', 'strict-source',
  'strict', 'loose', 'bypass-routing', 'do-not-fragment', 'df-bit', 'donotfrag', 'unlimited', 'interval', 'ttl', 'tos',
  'pattern', 'data', 'validate', 'monitor', 'gateway', 'port', 'ip-option', 'data-fill', 'detail', 'verbose', 'minttl',
  'maxttl', 'dstport', 'ingress', 'egress',
]);

const PROBE_TARGET = 'a ping or traceroute goes to one address or name';
const PROBE_NOT_ONE = 'a ping or traceroute is not sent to a broadcast, multicast or unspecified address';
const PROBE_ASCII = 'a ping or traceroute is written in plain ASCII';
const notAnOption = (word) => `"${word}" is not an option of a bounded ping or traceroute`;

/** A catalog's placeholder, filled in before the command is sent. */
const PROBE_PLACEHOLDER = /^\{[a-z_]+\}$/;
/** A host name: labels of letters, digits, `-` and `_`, the first a letter. */
const PROBE_NAME = /^[A-Za-z]([A-Za-z0-9_-]*[A-Za-z0-9])?(\.[A-Za-z0-9]([A-Za-z0-9_-]*[A-Za-z0-9])?)*$/;
/** A VRF's name, a source address or an interface's name. */
const PROBE_VALUE = /^[A-Za-z0-9_][A-Za-z0-9/._:-]{0,47}$/;

const probeReserved = (word) => {
  const lower = word.toLowerCase();
  return NOT_A_NAME.has(lower) || PING_OPTIONS.has(lower) || TRACEROUTE_OPTIONS.has(lower);
};

/** Why `word` is not a target, or null: an IPv4 address written without
 *  leading zeros that is one device's, or a name. */
function probeTarget(word) {
  if (PROBE_PLACEHOLDER.test(word)) return null;
  if (/^[0-9.]+$/.test(word)) {
    const parts = word.split('.');
    if (parts.length !== 4 || !parts.every((p) => /^(0|[1-9][0-9]{0,2})$/.test(p) && Number(p) <= 255)) return PROBE_TARGET;
    const first = Number(parts[0]);
    return first === 0 || first >= 224 ? PROBE_NOT_ONE : null;
  }
  return word.length <= 253 && PROBE_NAME.test(word) && !probeReserved(word) ? null : PROBE_TARGET;
}

const probeNumber = (word, max) => /^[1-9][0-9]{0,4}$/.test(word) && Number(word) <= max;
const probeValue = (word) => PROBE_PLACEHOLDER.test(word) || (PROBE_VALUE.test(word) && !probeReserved(word));

/** One option at `words[at]` and its value: how many words it took, or
 *  the reason it is refused. */
function probeOption(table, words, at, seen) {
  const word = words[at];
  const sets = table.get(word);
  if (sets === undefined) return notAnOption(word);
  if (seen.has(sets)) return `"${word}" repeats an option already given`;
  seen.add(sets);
  if (sets === 'numeric') return 1;
  const value = words[at + 1] ?? '';
  const max = { count: PROBE_MAX_COUNT, size: PROBE_MAX_SIZE, wait: PROBE_MAX_WAIT_S }[sets];
  if (max !== undefined) {
    if (!probeNumber(value, max)) return `"${word}" takes a number from 1 to ${max}`;
  } else if (!probeValue(value)) {
    return `"${word}" takes one name or address`;
  }
  return 2;
}

/** Why a ping or traceroute is not in its bounded form, or null: also
 *  null for a command that is neither. Only what stands before the first
 *  pipe is read. */
function probeRefusal(command) {
  const head = command.split('|')[0];
  let rest = head.split(' ').filter((w) => w !== '');
  const execute = rest[0] === 'execute';
  if (execute) rest = rest.slice(1);
  if (rest[0] !== 'ping' && rest[0] !== 'traceroute') return null;
  const table = rest[0] === 'ping' ? PING_OPTIONS : TRACEROUTE_OPTIONS;
  rest = rest.slice(1);
  // The words are split at spaces and nothing else, so nothing else may
  // stand between them.
  if (!/^[ -~]*$/.test(head)) return PROBE_ASCII;
  // Alone it asks for its target and its options one by one.
  if (rest.length === 0) return PROBE_TARGET;
  const seen = new Set();
  if (execute) {
    // FortiOS: the target and nothing else; its options are a command of their own.
    return probeTarget(rest[0]) ?? (rest.length > 1 ? notAnOption(rest[1]) : null);
  }
  let at = 0;
  if (rest[0] === 'vrf') {
    if (!probeValue(rest[1] ?? '')) return '"vrf" takes one name or address';
    seen.add('vrf');
    at = 2;
  } else if (rest[0] === 'host' || table.has(rest[0])) {
    // PAN-OS: the options first and `host <target>` last.
    while (at < rest.length && rest[at] !== 'host') {
      const took = probeOption(table, rest, at, seen);
      if (typeof took === 'string') return took;
      at += took;
    }
    if (at + 1 >= rest.length) return PROBE_TARGET;
    return probeTarget(rest[at + 1]) ?? (rest.length > at + 2 ? notAnOption(rest[at + 2]) : null);
  }
  if (at >= rest.length) return PROBE_TARGET;
  const refused = probeTarget(rest[at]);
  if (refused) return refused;
  at += 1;
  while (at < rest.length) {
    const took = probeOption(table, rest, at, seen);
    if (typeof took === 'string') return took;
    at += took;
  }
  return null;
}

export function allowlistVerdict(command) {
  if (typeof command !== 'string') return 'not a string';
  if (/[\r\n]/.test(command)) return 'carries a newline';
  const trimmed = command.trim();
  if (!trimmed) return 'empty';
  // A second command after the first, which some platforms run.
  if (trimmed.includes(';')) return 'carries a ";"';
  // What a shell would run as a second command, or write to a file.
  if (SHELL.some((op) => trimmed.includes(op))) return 'carries a shell operator';
  // A device answers "?" with its help where it stands and runs what is
  // typed after it joined to what came before: only as the last character,
  // by itself or after a space, with no filter beside it.
  const help = trimmed.indexOf('?');
  if (help !== -1 && (help !== trimmed.length - 1 || (help > 0 && trimmed[help - 1] !== ' ') || trimmed.includes('|'))) {
    return 'carries a "?" that is not its last character after a space';
  }
  const literal = LITERALS.some((l) => trimmed.startsWith(l)) || WHOLE.includes(trimmed);
  if (!literal && !VERB.test(trimmed)) return 'first word is not a read verb';
  const words = trimmed.split(/\s+/);
  const first = words[0].toLowerCase().replace(/^\//, '');
  if (FORBIDDEN.has(first) && !literal) return `forbidden verb "${first}"`;
  if (literal) {
    const w = words.find((x) => WRITE_WORDS.has(x.toLowerCase()));
    if (w) return `"${w.toLowerCase()}" changes the device`;
  }
  if (first === 'test' && !literal) {
    const rest = words.slice(1);
    if (!TEST_SIMULATIONS.some((s) => s.every((w, i) => rest[i] === w))) return '"test" only runs a lookup or a policy match';
  }
  if ((first === 'display' || first === 'dis') && !literal) {
    const second = (words[1] ?? '').toLowerCase();
    if (second.length >= 4 && DIAGNOSTIC_INFORMATION.startsWith(second)) {
      return '"display diagnostic-information" can write an archive to flash';
    }
  }
  if (first === 'diagnose') {
    const head = trimmed.split('|')[0].toLowerCase();
    const w = head.split(/\s+/).flatMap((x) => x.split('-')).find((x) => DIAGNOSE_ACTS.has(x));
    if (w) return `"${w}" in a diagnose command acts on the device`;
  }
  if (!literal) {
    const refused = probeRefusal(trimmed);
    if (refused) return refused;
  }
  if (!literal && trimmed.startsWith('/')) {
    // RouterOS runs what is between brackets as a command of its own.
    if (trimmed.includes('[')) return 'carries a "["';
    const at = words.includes('print') ? words.indexOf('print') : words.length;
    for (const w of words.slice(0, at).flatMap((x) => x.split('/')).map((x) => x.toLowerCase())) {
      if (WRITE_WORDS.has(w) || FORBIDDEN.has(w)) return `"${w}" changes the device`;
    }
    if (words.slice(at).some((w) => w.toLowerCase().startsWith('file='))) return '"file=" writes a file on the device';
  }
  const pipes = trimmed.split('|').slice(1);
  for (const pipe of pipes) {
    const stage = pipe.trim().split(/\s+/);
    const target = stage[0] ?? '';
    // `show run | include ^ip route |^router ` — a regex alternation inside an include, not a new pipe.
    if (target === '' || target.startsWith('^') || target.startsWith('[')) continue;
    if (!FILTERS.has(target)) return `pipe target "${target}" is not a filter`;
    if (pipeWrites(target, stage.slice(1))) return `pipe into "${target}" writes a file or runs a command`;
  }
  return 'ok';
}
