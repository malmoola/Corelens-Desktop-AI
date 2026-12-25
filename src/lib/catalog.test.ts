/**
 * The discovery catalog, held to its sources from the page side.
 * The Rust crate does the deep check; this one
 * keeps the JavaScript allowlist, the reconciliation script and the
 * checked-in YAML in step with each other and with ntc-templates' index.
 */
import { existsSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';

import Ajv2020 from 'ajv/dist/2020';
import { describe, expect, it } from 'vitest';
import YAML from 'yaml';

import { allowlistVerdict } from '../../scripts/allowlist.mjs';
import { expandIndexCommand, loadIndex, matchIndex } from '../../scripts/reconcile-ntc.mjs';
import { OFFERED_PLATFORMS } from './collectAgain';
import { readText } from './sourceText.fixture';

const root = resolve(__dirname, '../..');
const catalogDir = join(root, 'resources/catalog');
const ntcDir = join(root, 'resources/templates/ntc');
const testsDir = join(root, 'resources/templates/tests');

interface Command {
  id: string;
  cmd: string;
  gate: string;
  parser: string;
  cli_parser?: string;
  also?: string[];
  feeds: string[];
  verified: 'lab' | 'docs' | 'unverified';
  evidence?: string;
}
interface Catalog {
  os: string;
  ntc_platform: string | null;
  phase: number;
  fingerprint: { probe: string; match_regex: string } | null;
  caps_probe: { id: string; cmd: string; flags: Record<string, string> }[];
  commands: Command[];
  live_path: Command[];
}

// Every catalog, parsed once for all the tests, which only read them: each
// test parsing them again made a few of these tests take seconds on a busy
// machine, past the default time for one test.
let parsed: readonly Catalog[] | undefined;
const catalogs = (): readonly Catalog[] =>
  (parsed ??= readdirSync(catalogDir)
    .filter((f) => f.endsWith('.yaml'))
    .sort()
    .map((f) => YAML.parse(readText(join(catalogDir, f))) as Catalog));

// ntc-templates' index, read once for all the tests, which only read it.
let loadedIndex: ReturnType<typeof loadIndex> | undefined;
const ntcIndex = () => (loadedIndex ??= loadIndex(ntcDir));

describe('the read-only allowlist (JavaScript side)', () => {
  it('agrees with the shared fixture that Rust also runs', () => {
    const cases = JSON.parse(readText(join(catalogDir, 'allowlist-cases.json'))) as { command: string; verdict: string }[];
    expect(cases.length).toBeGreaterThanOrEqual(20);
    for (const c of cases) expect(allowlistVerdict(c.command), c.command).toBe(c.verdict);
  });

  it('refuses what is not a string', () => {
    expect(allowlistVerdict(42)).toBe('not a string');
  });
});

describe('ntc-templates index matching, the way clitable does it', () => {
  it('expands [[completion]] shorthand exactly as textfsm does', () => {
    expect(expandIndexCommand('sh[[ow]] ver[[sion]]')).toBe('sh(o(w)?)? ver(s(i(o(n)?)?)?)?');
  });

  it('matches a platform regex and a command prefix, and stops at a word boundary', () => {
    const index = ntcIndex();
    expect(matchIndex(index, 'cisco_ios', 'show version')?.template).toBe('cisco_ios_show_version.textfsm');
    expect(matchIndex(index, 'cisco_ios', 'sh ver')?.template).toBe('cisco_ios_show_version.textfsm');
    expect(matchIndex(index, 'hp_procurve', 'show system')?.template).toBe('hp_procurve_show_system.textfsm');
    expect(matchIndex(index, 'cisco_ftd', 'show arp')?.template).toBe('cisco_asa_show_arp.textfsm');
    expect(matchIndex(index, 'cisco_ios', 'show ip route vrf X')?.template).toBe('cisco_ios_show_ip_route.textfsm');
    // clitable would hand this the standby template; we do not.
    expect(matchIndex(index, 'cisco_ios', 'show stackwise-virtual')).toBeNull();
  });
});

describe('every checked-in catalog', () => {
  const schema = JSON.parse(readText(join(catalogDir, 'schema.json')));
  const validate = new Ajv2020({ allErrors: true, strict: false }).compile(schema);
  const index = ntcIndex();
  // Read while the tests are collected, as the schema and the index are.
  catalogs();
  // The platforms ntc-templates has captures for, longest name first, so
  // that a template's name is matched to the most specific one.
  const platforms = readdirSync(testsDir).sort((a, b) => b.length - a.length);

  it('fits resources/catalog/schema.json', () => {
    for (const c of catalogs()) {
      const ok = validate(c);
      expect(ok, `${c.os}: ${JSON.stringify(validate.errors?.slice(0, 5))}`).toBe(true);
    }
  });

  it('sends nothing the allowlist refuses, api paths aside', () => {
    for (const c of catalogs()) {
      for (const cmd of [...c.commands, ...c.live_path]) {
        // An api command with a CLI reading is sent over SSH as well.
        if (cmd.parser === 'api' && !cmd.cli_parser) continue;
        expect(allowlistVerdict(cmd.cmd), `${c.os} ${cmd.id}`).toBe('ok');
        // The other form is sent too.
        const fallback = (cmd as { fallback?: string }).fallback;
        if (fallback) expect(allowlistVerdict(fallback), `${c.os} ${cmd.id} fallback`).toBe('ok');
      }
      for (const p of c.caps_probe) expect(allowlistVerdict(p.cmd), `${c.os} probe ${p.id}`).toBe('ok');
      if (c.fingerprint) expect(allowlistVerdict(c.fingerprint.probe)).toBe('ok');
    }
  });

  it('gives a CLI reading only to an api command, and holds it to the allowlist', () => {
    let seen = 0;
    for (const c of catalogs()) {
      for (const cmd of c.commands) {
        if (!cmd.cli_parser) continue;
        seen += 1;
        expect(cmd.parser, `${c.os} ${cmd.id}`).toBe('api');
        expect(cmd.cli_parser, `${c.os} ${cmd.id}`).not.toBe('api');
        expect(allowlistVerdict(cmd.cmd), `${c.os} ${cmd.id}`).toBe('ok');
      }
    }
    expect(seen).toBeGreaterThanOrEqual(5);
  });

  it('names only templates that exist, and each is the one the index would pick for that command', () => {
    for (const c of catalogs()) {
      for (const cmd of c.commands) {
        const names = [cmd.parser, ...(cmd.also ?? [])].filter((p) => p.startsWith('textfsm:')).map((p) => p.slice('textfsm:'.length));
        for (const name of names) expect(existsSync(join(ntcDir, `${name}.textfsm`)), `${c.os} ${cmd.id}: ${name}`).toBe(true);
        if (cmd.parser.startsWith('textfsm:') && c.ntc_platform) {
          const probe = cmd.cmd.replace(/\{(\w+)\}/g, 'X');
          const hit = matchIndex(index, c.ntc_platform, probe);
          expect(hit?.template.split(':')[0], `${c.os} ${cmd.id}: ${cmd.cmd}`).toBe(`${names[0]}.textfsm`);
        }
      }
    }
  });

  // The index matches the start of a command, so it gives a longer command
  // the template of a shorter one, whose reply is another. Each pair that is
  // meant to be is here with why the template reads it.
  const SAME_REPLY: Record<string, string> = {
    'aoscx show interface vxlan 1 vni': 'the interface itself, before the VNIs',
    'cisco_asa show running-config object-group network': 'the same lines as `show object-group network`',
    'cisco_asa show vpn-sessiondb summary': 'the summary is what the command prints alone',
    'cisco_ios show vlan brief': 'the first table of `show vlan`',
    'cisco_ios show ip route static': 'the table with one protocol in it',
    'cisco_iosxr show ipv4 interface brief': "the platform's own spelling",
    'cisco_iosxr show route static': 'the table with one protocol in it',
    'cisco_iosxr show hsrp brief': 'the brief table is what the template was captured from',
    'cisco_wlc_aireos show wlan summary': 'the template is named by the short form',
    'cisco_wlc_aireos show mobility summary': 'the template is named by the short form',
  };

  it('reads no command with the template of another, but where the reply is the same', () => {
    const pairs: string[] = [];
    for (const c of catalogs()) {
      for (const cmd of c.commands) {
        if (!cmd.parser.startsWith('textfsm:')) continue;
        const words = (s: string) => s.toLowerCase().split(/[^a-z0-9]+/).filter(Boolean);
        const template = new Set(words(cmd.parser));
        // A name in braces and the word before it only narrow the reply.
        const asked = words(cmd.cmd.split('|')[0]!.replace(/\S+ \{\w+\}/g, '')).filter((w) => w !== 'vrf' && w !== 'all');
        if (asked.some((w) => !template.has(w))) pairs.push(`${c.os} ${cmd.cmd}`);
      }
    }
    expect(pairs.sort()).toEqual(Object.keys(SAME_REPLY).sort());
  });

  it('claims lab only where a fixture or a hardware-met reader exists', () => {
    for (const c of catalogs()) {
      for (const cmd of c.commands) {
        if (cmd.verified !== 'lab') continue;
        const fromNtc = /ntc-templates tests \((\d+) captures\)/.exec(cmd.evidence ?? '');
        if (fromNtc) {
          const named = [cmd.parser, (cmd as { shadow?: string }).shadow ?? '', ...(cmd.also ?? [])].find((p) => p.startsWith('textfsm:')) ?? '';
          const name = named.slice('textfsm:'.length);
          const platform = platforms.find((p) => name.startsWith(p + '_'));
          expect(platform, `${c.os} ${cmd.id}: ${name}`).toBeDefined();
          const dir = join(testsDir, platform!, name.slice(platform!.length + 1));
          const raws = existsSync(dir) ? readdirSync(dir).filter((f) => f.endsWith('.raw')) : [];
          expect(raws.length, `${c.os} ${cmd.id}: ${dir}`).toBe(Number(fromNtc[1]));
          for (const raw of raws) expect(existsSync(join(dir, raw.replace(/\.raw$/, '.yml'))), `${dir}/${raw} has no .yml`).toBe(true);
        } else {
          expect(cmd.evidence, `${c.os} ${cmd.id}`).toMatch(/Corelens .* reader/);
        }
      }
    }
  });

  // A platform offered with no catalog behind it ends every device of the
  // run as not recognised: the device is not asked what it is.
  it('is behind every platform the Collect form offers, each offered once', () => {
    const known = new Set(catalogs().map((c) => c.os));
    for (const os of OFFERED_PLATFORMS) expect(known.has(os), `${os} is offered and no catalog has that OS`).toBe(true);
    expect(new Set(OFFERED_PLATFORMS).size).toBe(OFFERED_PLATFORMS.length);
  });

  it('marks unverified exactly the commands with no template and no structured output', () => {
    for (const c of catalogs()) {
      for (const cmd of c.commands) {
        if (cmd.parser === 'none') expect(cmd.verified, `${c.os} ${cmd.id}`).toBe('unverified');
        if (cmd.verified === 'unverified') expect(cmd.parser, `${c.os} ${cmd.id}`).toBe('none');
      }
    }
  });
});

describe('the reconciliation table', () => {
  it('is checked in and its capture list is what the catalogs mark unverified', () => {
    const table = JSON.parse(readText(join(root, 'docs/DISCOVERY-RECONCILIATION.json'))) as { os: string; command: string; kind: string; gate: string }[];
    const none = new Set(table.filter((r) => r.kind === 'none' && !r.gate.startsWith('live-path')).map((r) => `${r.os}\u0000${r.command}`));
    for (const c of catalogs()) {
      for (const cmd of c.commands) {
        if (cmd.verified === 'unverified') expect(none.has(`${c.os}\u0000${cmd.cmd}`), `${c.os}: ${cmd.cmd} is unverified but not in the table's list`).toBe(true);
      }
    }
  });
});
