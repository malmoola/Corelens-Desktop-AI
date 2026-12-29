import { existsSync, readdirSync } from 'fs';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

/**
 * The licence promises, checked rather than trusted.
 *
 * Corelens Desktop AI is sold under a commercial end-user licence. Three
 * things follow that are easy to break by accident and expensive to break in
 * front of a customer: a manifest or a page quietly claiming a different
 * licence, the licence losing a clause a component's own licence requires of
 * it, and a dependency arriving under a licence that a proprietary build may
 * not ship. Each is one commit away at any time, so none is left to memory.
 */
const root = fileURLToPath(new URL('../..', import.meta.url));
const read = (p: string) => readText(`${root}/${p}`);

const LICENCE_ID = 'LicenseRef-Ritaj-Commercial';
const PUBLISHER = 'Ritaj LLC';
/** The publisher's public page for this product: the licence, the notices,
 *  the privacy policy and where to ask. */
const REPOSITORY = 'github.com/Ritaj-LLC/corelens-desktop-ai-public';
/** Where the source is kept, which the public cannot open. */
const SOURCE = 'malmoola/Corelens-Desktop-AI';
/** Where a copy asks whether there is a newer release. */
const UPDATES = 'https://updates.ritajit.com/corelens-desktop-ai/latest.json';
/** The catalogue's lines that About and Settings → Licence show. */
const aboutLines = () => read('src/i18n/en.ts').split('\n').filter((l) => /^\s*'(about|licence)\./.test(l));

describe('what Corelens says its own licence is', () => {
  it('ships a LICENSE file carrying the terms', () => {
    const licence = read('LICENSE');
    const flat = licence.replace(/\s+/g, ' ');
    expect(licence).toContain('End-User Licence Agreement');
    expect(flat).toContain('is commercial software published by Ritaj LLC');
    expect(flat).toContain('It is licensed, not sold.');
    expect(licence).toContain(PUBLISHER);
    expect(licence).toContain(`© 2026 ${PUBLISHER}. All rights reserved.`);
    // The trial, the licence file and read-only, as the application does them.
    expect(flat).toMatch(/for 14 days from the first time it starts/);
    expect(flat).toMatch(/A licence file names its holder, its seats, its expiry date, its features and its licence identifier/);
    expect(flat).toMatch(/with no network call/);
    expect(flat).toMatch(/becomes read-only/);
    expect(flat).toMatch(/never hides or deletes your data/);
  });

  // The product is sold: nothing a customer reads may still say it is free
  // or may be passed on.
  it('says nowhere that it is free or may be passed on', () => {
    const free = /free (to use|of charge)|is free\b|free\.|pass it on|may be passed on|never for a fee|given away/i;
    for (const f of ['LICENSE', 'README.md', 'docs/BRAND_AND_LICENSING.md', 'docs/PRIVACY.md']) {
      expect(read(f).replace(/\s+/g, ' '), f).not.toMatch(free);
    }
    expect(read('LICENSE')).not.toMatch(/\bfree\b/i);
    const about = read('src/components/TopBar.tsx');
    const aboutText = about.slice(about.indexOf('function AboutDialog'));
    expect(aboutText.replace(/\s+/g, ' ')).not.toMatch(free);
    const en = read('src/i18n/en.ts');
    for (const line of en.split('\n').filter((l) => /^\s*'(about|licence)\./.test(l))) {
      expect(line).not.toMatch(free);
    }
    // The notices' own header, written by the generator.
    expect(read('scripts/third-party-notices.mjs').split('\n').slice(0, 10).join(' ')).not.toMatch(/free to use/i);
    const notices = existsSync(`${root}/THIRD-PARTY-NOTICES.md`) ? read('THIRD-PARTY-NOTICES.md') : '';
    const head = notices.slice(0, notices.indexOf('Generated from'));
    expect(head.replace(/\s+/g, ' ')).toContain('is commercial software, licensed by Ritaj LLC');
    expect(head).not.toMatch(/free/i);
  });

  it('names the company that publishes it, and no person', () => {
    // The publisher is the company, wherever the app, its installer or its
    // pages say who made it.
    for (const f of [
      'LICENSE',
      'README.md',
      'docs/BRAND_AND_LICENSING.md',
      'src/components/TopBar.tsx',
      'src-tauri/tauri.conf.json',
      'package.json',
      'src-tauri/Cargo.toml',
      'crates/corelens-catalog/Cargo.toml',
      'crates/corelens-collect/Cargo.toml',
      'crates/corelens-discover/Cargo.toml',
      'crates/corelens-formats/Cargo.toml',
      'crates/corelens-meraki/Cargo.toml',
      'crates/corelens-path/Cargo.toml',
      'crates/corelens-policy/Cargo.toml',
      'crates/corelens-probe/Cargo.toml',
      'crates/corelens-topology/Cargo.toml',
      'crates/corelens-mcp/Cargo.toml',
      'crates/corelens-diagnose/Cargo.toml',
      'crates/corelens-endpoints/Cargo.toml',
      'crates/corelens-impact/Cargo.toml',
      'crates/corelens-query/Cargo.toml',
      'crates/corelens-intent/Cargo.toml',
      'crates/corelens-licence/Cargo.toml',
      'crates/corelens-licence-issuer/Cargo.toml',
      'crates/corelens-machine/Cargo.toml',
    ]) {
      // Where the releases are is an address, not a statement of who made
      // the app: the account in it is left out of the search.
      const text = read(f).replaceAll(REPOSITORY, '');
      expect(text, f).not.toMatch(/almoola|mohammed|linkedin/i);
    }
    expect(read('README.md')).toContain(PUBLISHER);
    expect(read('src/components/TopBar.tsx')).toContain(PUBLISHER);
    expect(JSON.parse(read('package.json')).author.name).toBe(PUBLISHER);
  });

  // The source is not public. A link to it, in the app or in a document a
  // person is sent to, opens a page that says nothing is there.
  it('sends nobody to an address the public cannot open', () => {
    for (const f of [
      'LICENSE',
      'package.json',
      'src-tauri/tauri.conf.json',
      'src/components/TopBar.tsx',
      'src/components/EmptyState.tsx',
      'src/components/SettingsView.tsx',
      'src/i18n/en.ts',
      'docs/PRIVACY.md',
      'docs/USER_GUIDE.md',
      'docs/INSTALL-WINDOWS.md',
      'docs/INSTALL-MACOS.md',
      'docs/SECURITY-OVERVIEW.md',
      'docs/ADMIN-POLICY.md',
      'docs/RELEASE-NOTES.md',
      'docs/AI-CHAT.md',
      'docs/DIAGNOSE.md',
      'resources/hosts.json',
    ]) {
      expect(read(f), f).not.toContain(SOURCE);
    }
    expect(read('LICENSE')).toContain(`https://${REPOSITORY}`);
    expect(read('src/components/TopBar.tsx')).toContain(`https://${REPOSITORY}`);
    expect(read('src/components/EmptyState.tsx')).toContain(`https://${REPOSITORY}`);
    expect(read('docs/PRIVACY.md')).toContain(`https://${REPOSITORY}/issues`);
    const pkg = JSON.parse(read('package.json'));
    expect(pkg.homepage).toBe(`https://${REPOSITORY}`);
    expect(JSON.parse(read('src-tauri/tauri.conf.json')).bundle.homepage).toBe(`https://${REPOSITORY}`);
  });

  it('does not say the source is published', () => {
    for (const f of ['LICENSE', 'README.md', 'src/components/TopBar.tsx']) {
      expect(read(f).replace(/\s+/g, ' '), f).not.toMatch(/source (code )?is published/i);
    }
    // About's licence text lives in the catalogue.
    for (const line of aboutLines()) {
      expect(line).not.toMatch(/source (code )?is published/i);
    }
  });

  // The update check goes to an address of the publisher's, and what the
  // app and the policy say of it names that address and no other.
  it('asks the publisher\u2019s own address for a newer release, and says so', () => {
    const endpoints = JSON.parse(read('src-tauri/tauri.conf.json')).plugins.updater.endpoints as string[];
    expect(endpoints).toEqual([UPDATES]);
    const host = new URL(UPDATES).host;
    const en = read('src/i18n/en.ts');
    expect(en).toContain(host);
    const said = (key: string) => en.split('\n').find((l) => l.includes(`'${key}'`)) ?? '';
    for (const key of ['settings.updateChecking', 'settings.updateOnStartHint']) {
      expect(said(key), key).not.toMatch(/github/i);
    }
    // The check asks the publisher's address; GitHub is named only as where
    // an update that is installed is downloaded from.
    expect(said('settings.updatesHint')).toContain(host);
    expect(said('settings.updatesHint')).toMatch(/downloaded from the publisher\\u2019s installers on GitHub/);
    expect(said('settings.updatesHint')).not.toMatch(/contacts GitHub|asks GitHub/i);
    // What the Updates section points at is the public page, not a
    // Releases page nobody can open.
    expect(said('settings.updateReleases')).toContain(REPOSITORY);
    expect(said('settings.updateReleases')).not.toMatch(/Releases page/);
    const policy = read('docs/PRIVACY.md').replace(/\s+/g, ' ');
    expect(policy).toContain(host);
    expect(policy).not.toMatch(/check GitHub for a newer release/i);
    // The check and an update's download are what reach the publisher's
    // addresses, and the policy may not say that nothing does.
    expect(policy).not.toMatch(/None of these goes to Ritaj LLC/);
    expect(policy).toMatch(/the installer is downloaded from Ritaj LLC's installers on GitHub/);
    // The download is of a public file: the application holds no pass, token
    // or other credential for it, and the policy says so.
    expect(policy).toMatch(/public files, and the application holds no password, token or key for them/);
    expect(policy).not.toMatch(/a pass built into the application/);
    expect(read('src/components/TopBar.tsx').replace(/\s+/g, ' ')).not.toMatch(/release on GitHub|never contacts a server of its own/);
    expect(read('docs/USER_GUIDE.md').replace(/\s+/g, ' ')).not.toMatch(/GitHub Releases page|why GitHub could not be reached/);
  });

  // About and the policy name every kind of request the application can
  // make. The hosts it can contact are listed in resources/hosts.json, so a
  // host added there has to be said in both, or be one that is no request
  // of the application's.
  it('names every kind of request, in About and in the policy', () => {
    const hosts = JSON.parse(read('resources/hosts.json')) as { fixed: { hosts: string[] }[]; ignore: { hosts: string[] }[] };
    const policy = read('docs/PRIVACY.md').replace(/\s+/g, ' ');
    const about = read('src/i18n/en.ts').split('\n').filter((l) => l.includes(`'about.privacy`)).join(' ');
    const said: Record<string, [RegExp, RegExp] | null> = {
      'updates.ritajit.com': [/`updates\.ritajit\.com`, whether there is a newer release/, /updates\.ritajit\.com: whether there is a newer release/],
      'github.com': [/installers on GitHub/, /downloaded from GitHub/],
      '*.githubusercontent.com': [/installers on GitHub/, /downloaded from GitHub/],
      'id.cisco.com': [/`id\.cisco\.com`/, /Cisco, NIST, CISA and Palo Alto Networks/],
      'apix.cisco.com': [/`apix\.cisco\.com`/, /Cisco, NIST, CISA and Palo Alto Networks/],
      'services.nvd.nist.gov': [/`services\.nvd\.nist\.gov`/, /Cisco, NIST, CISA and Palo Alto Networks/],
      'www.cisa.gov': [/`www\.cisa\.gov`/, /Cisco, NIST, CISA and Palo Alto Networks/],
      'security.paloaltonetworks.com': [/`security\.paloaltonetworks\.com`/, /Cisco, NIST, CISA and Palo Alto Networks/],
      'api.anthropic.com': [/Anthropic/, /The AI provider you chose/],
      'api.openai.com': [/OpenAI/, /The AI provider you chose/],
      'api.meraki.com': [/Meraki's Dashboard API/, /Meraki’s Dashboard/],
      // A link handed to the person's browser, and this computer itself.
      'reactflow.dev': null,
      localhost: null,
      '127.0.0.1': null,
      '::1': null,
    };
    const cloudFmc: [RegExp, RegExp] = [/cloud-delivered FMC/, /cloud-delivered FMC/];
    for (const host of hosts.fixed.flatMap((h) => h.hosts)) {
      const rule = /^api\.\w+\.security\.cisco\.com$/.test(host) ? cloudFmc : said[host];
      expect(rule, `${host} is contacted, and nothing here says how About and the policy name it`).not.toBeUndefined();
      if (!rule) continue;
      expect(policy, `the policy, of ${host}`).toMatch(rule[0]);
      expect(about, `About, of ${host}`).toMatch(rule[1]);
    }
    for (const text of [policy, about]) expect(text).toMatch(/syslog server/);
    expect(about).not.toMatch(/one request it can make/i);
    // An administrator's policy turns forwarding on without the person.
    expect(read('docs/ADMIN-POLICY.md')).toMatch(/`auditSyslog`/);
    expect(policy).toMatch(/administrator manages, a policy can name a syslog server.*every project's ledger.*without your turning anything on/i);
    expect(about).toMatch(/administrator’s policy on this computer names one: every project’s audit records/);
    // A host the advisory sources ask is never listed as one nobody asks.
    for (const f of ['cisco', 'nvd', 'kev', 'paloalto']) {
      const asked = [...read(`crates/corelens-advisories/src/${f}.rs`).matchAll(/^pub const \w*HOST: &str = "([^"]+)";/gm)].map((m) => m[1]!);
      expect(asked.length, f).toBeGreaterThan(0);
      for (const host of asked) {
        expect(hosts.fixed.some((h) => h.hosts.includes(host)), host).toBe(true);
        expect(hosts.ignore.some((h) => h.hosts.includes(host)), host).toBe(false);
      }
    }
  });

  // Read-only is explained in the licence, the README and Settings, and
  // each names everything the application refuses while it lasts.
  it('says everything read-only refuses', () => {
    const gate = read('src-tauri/src/licence/mod.rs');
    const what = gate.slice(gate.indexOf('fn what(self)'), gate.indexOf('fn what(self)') + 1200);
    expect(what).toContain('"approve an investigation"');
    expect(what).toContain('"start a live session"');
    const licence = read('LICENSE').replace(/\s+/g, ' ');
    const section4 = licence.slice(licence.indexOf('4. WHEN THE TRIAL'), licence.indexOf('5. WHAT YOU MAY NOT DO'));
    const readme = read('README.md').replace(/\s+/g, ' ');
    const readmeReadOnly = readme.slice(readme.indexOf('When the trial or the licence ends'), readme.indexOf('What you make with it is yours'));
    const waits = aboutLines().find((l) => l.includes(`'licence.readOnly.waits'`)) ?? '';
    for (const [where, text] of [['LICENSE', section4], ['README.md', readmeReadOnly], ['licence.readOnly.waits', waits]] as const) {
      expect(text, where).toMatch(/collection runs, crawls and backups/);
      expect(text, where).toMatch(/diagnoses that contact devices/);
      expect(text, where).toMatch(/approving an investigation/);
      expect(text, where).toMatch(/starting a live session/);
      expect(text, where).toMatch(/checks and (network )?sweeps/);
      expect(text, where).toMatch(/connecting to devices/);
      expect(text, where).toMatch(/exports?, reports? and print/i);
      expect(text, where).toMatch(/editing/);
      expect(text, where).toMatch(/saving/);
    }
  });

  // The trial's record is kept in the keychain so that a reinstall does
  // not start a new trial; the policy may not promise that removing the
  // data folder removes everything.
  it('says what removing the application leaves in the keychain', () => {
    const policy = read('docs/PRIVACY.md').replace(/\s+/g, ' ');
    expect(policy).not.toMatch(/Removing the application and its data folder removes the rest\./);
    expect(policy).toMatch(/stays in the system's keychain/);
    expect(policy).toMatch(/so that reinstalling does not start a new trial/);
    expect(policy).toMatch(/Keychain Access on a Mac or Credential Manager on Windows/);
  });

  // What a request code is made from differs by system, and so does what
  // keeps it or changes it. The policy, the guide and the page say which,
  // and the limits an offline check has are written down where the check is.
  it('says what the request code is read from on each system and what moves it', () => {
    const policy = read('docs/PRIVACY.md').replace(/\s+/g, ' ');
    // A Mac's value is its hardware UUID, which a reinstall keeps; it is
    // not an identifier the system keeps for its installation.
    expect(policy).not.toMatch(/identifier the operating system keeps for its own installation \(`MachineGuid` on Windows, `IOPlatformUUID` on a Mac/);
    expect(policy).toMatch(/`IOPlatformUUID`, the Mac's hardware UUID, which stays the same when macOS is reinstalled/);
    expect(policy).toMatch(/system UUID from the computer's firmware/);
    const guide = read('docs/USER_GUIDE.md').replace(/\s+/g, ' ');
    expect(guide).not.toMatch(/A new or rebuilt computer needs a new licence/);
    expect(guide).toMatch(/A Mac keeps its request code when macOS is reinstalled or the Mac is erased/);
    expect(guide).toMatch(/On Linux the code comes from `\/etc\/machine-id`/);
    const hint = aboutLines().find((l) => l.includes(`'licence.request.hint'`)) ?? '';
    expect(hint).not.toMatch(/a new or rebuilt computer needs a new licence/);
    const gate = read('src-tauri/src/licence/mod.rs').replace(/\/\/!\s*/g, '').replace(/\s+/g, ' ');
    expect(gate).toMatch(/root can write another computer's `machine-id`/);
    expect(gate).toMatch(/a Mac sold after it was erased keeps its code/);
  });

  it('reserves copying, passing on, selling, modifying and reverse engineering', () => {
    const licence = read('LICENSE').replace(/\s+/g, ' ');
    expect(licence).toMatch(/you may not, without prior written permission from Ritaj LLC/);
    expect(licence).toMatch(/sell, resell, rent, lease, lend, sublicense, distribute or pass on Corelens/);
    expect(licence).toMatch(/derivative works/);
    expect(licence).toMatch(/reverse engineer, decompile or disassemble Corelens/);
    expect(licence).toMatch(/work around or alter the licence check, the trial or the read-only state/);
  });

  // What the components Corelens ships require of the licence it is sold
  // under. Each clause is there because a component's licence asks for it.
  it('keeps the clauses its components\u2019 licences require', () => {
    const licence = read('LICENSE').replace(/\s+/g, ' ');
    // Every component keeps its own licence, which prevails for it, and the
    // MPL's source rights are left alone (MPL-2.0 3.2(b)).
    expect(licence).toContain('Each component is licensed to you under its own licence, and that licence governs your use of that component.');
    expect(licence).toContain('Nothing in this agreement limits or alters the rights that a component\'s licence gives you');
    expect(licence).toMatch(/Mozilla Public License 2\.0 to obtain the source code/);
    expect(licence).toContain('the component\'s licence prevails');
    // GNU libiconv, in the Visio converter the Windows installer carries,
    // is LGPL: the customer may modify it and reverse engineer to debug
    // that, overriding the general restriction.
    expect(licence).toMatch(/GNU Lesser General Public License, version 2\.1 or later/);
    expect(licence).toMatch(/Despite section 5, you may modify GNU libiconv, and any other component that THIRD-PARTY-NOTICES\.md lists under that licence/);
    expect(licence).toMatch(/replace it in your installation with a modified version/);
    expect(licence).toMatch(/reverse engineer Corelens to the extent needed to debug such modifications/);
    // LGPL-2.1 section 6 asks that the work using the library may be
    // modified for the customer's own use: the converter's programs load
    // it, so their files may be changed to work with a modified one.
    expect(licence).toMatch(/modify the Visio converter's own files to the extent needed to use it with a modified version of such a component/);
    expect(licence).not.toMatch(/This permission covers those components and the debugging of your modifications to them only/);
    // Where it is installed, which is where the notices say it is and
    // where the installer puts it.
    expect(licence).toContain('the visio folder of the installation directory on Windows');
    expect(read('THIRD-PARTY-NOTICES.md')).toContain('in the `visio` folder of the installation directory on Windows');
    expect(JSON.parse(read('src-tauri/tauri.visio.conf.json')).bundle.resources).toEqual({ 'visio/': 'visio/' });
    // The component the licence names is the one the notices list under
    // the LGPL alone, and it is one of the converter's files.
    const lgpl = (JSON.parse(read('scripts/visio/packages.json')) as { packages: { name: string; licence: string }[] }).packages
      .filter((p) => /\bLGPL/.test(p.licence) && !/ OR /.test(p.licence))
      .map((p) => p.name);
    expect(lgpl).toEqual(['GNU libiconv']);
    const listed = read('THIRD-PARTY-NOTICES.md').split('## LGPL components')[1]?.split('\n## ')[0] ?? '';
    expect(listed.split('\n').filter((l) => l.startsWith('- **')).map((l) => l.replace(/^- \*\*(.+?) \(.*$/, '$1'))).toEqual(lgpl);
    // No second program is installed any more: the licence names no
    // folder of one.
    expect(licence).not.toMatch(/sidecar|site-packages|paramiko|Python/i);
    expect(licence).toMatch(/It does not cover the Microsoft Distributable Code/);
    // The Visual C++ runtime, which is in the application itself: the
    // terms Microsoft requires its distributors to pass on.
    expect(licence).toMatch(/Microsoft Visual C\+\+ runtime code \("Microsoft Distributable Code"\), in the application\. For that code, you may not:/);
    expect(licence).toMatch(/alter any copyright, trademark or patent notice in it/);
    expect(licence).toMatch(/use Microsoft's trademarks in the name of a program or in a way that suggests a program comes from or is endorsed by Microsoft/);
    expect(licence).toMatch(/run it on a platform other than Microsoft operating systems, run-time technologies or application platforms/);
    expect(licence).toMatch(/include it in malicious, deceptive or unlawful programs/);
    expect(licence).toMatch(/Microsoft and its suppliers provide the Microsoft Distributable Code "as is"/);
    // AI answers are checked before they are acted on.
    expect(licence).toMatch(/Answers from an AI model can be wrong/);
  });

  it('says it is not affiliated with the companies it names', () => {
    const names = ['Anthropic', 'OpenAI', 'Snowflake', 'Ollama', 'Cisco', 'Fortinet', 'Palo Alto Networks', 'Juniper', 'Arista', 'HPE', 'Aruba'];
    const licence = read('LICENSE').replace(/\s+/g, ' ');
    const readme = read('README.md').replace(/\s+/g, ' ');
    const en = read('src/i18n/en.ts');
    const about = en.split('\n').find((l) => l.includes(`'about.trademarks'`)) ?? '';
    for (const name of names) {
      expect(licence, name).toContain(name);
      expect(readme, name).toContain(name);
      expect(about, name).toContain(name);
    }
    expect(licence).toContain('not affiliated with, endorsed by or sponsored by any of them');
    expect(readme).toContain('not affiliated with or endorsed by any of them');
    expect(about).toContain('not affiliated with or endorsed by any of them');
  });

  // There is one edition, the publisher's own copy: the licence offers no
  // Mac App Store edition, and About has no wording for one.
  it('does not offer a Mac App Store edition under this licence', () => {
    const licence = read('LICENSE').replace(/\s+/g, ' ');
    expect(licence).toContain('A Mac App Store edition of Corelens is not offered under this agreement for now.');
    expect(read('README.md').replace(/\s+/g, ' ')).toContain('A Mac App Store edition of Corelens is not offered under this licence for now.');
    const en = read('src/i18n/en.ts');
    expect(en).not.toMatch(/'about\.licence\.store/);
    expect(en).toContain(`'about.licence.lead': 'Corelens Desktop AI is commercial software.'`);
    const about = read('src/components/TopBar.tsx');
    expect(about).toContain(`t('about.licence.lead')`);
    expect(about).not.toContain('about.licence.store');
    // About says the licence state the application worked out.
    expect(about).toContain('licenceSentence(licence)');
  });

  it('claims no trademark on the name', () => {
    // The ™ reached the installer's licence page, asserting a mark that is not
    // owned, on a name an established company already uses.
    for (const f of ['LICENSE', 'README.md', 'src/components/TopBar.tsx']) {
      expect(read(f), f).not.toContain('™');
    }
    // About's licence text lives in the catalogue.
    expect(aboutLines().length).toBeGreaterThan(5);
    for (const line of aboutLines()) {
      expect(line).not.toContain('™');
      expect(line).not.toContain('\\u2122');
    }
    // The sentence wraps in the file, so match it the way it is written.
    expect(read('LICENSE').replace(/\s+/g, ' ')).toContain('The names "Corelens Desktop AI" and "Corelens" are used for this program; no trademark is claimed in either.');
  });

  // The release notes go to the public page with the licence: the newest
  // word on the licence there is the commercial one.
  it('announces the licence in the release notes', () => {
    const notes = read('docs/RELEASE-NOTES.md');
    const entry = notes.slice(notes.indexOf('**Changed: the licence**'));
    const first = entry.slice(0, entry.indexOf('\n\n')).replace(/\s+/g, ' ');
    expect(first).toContain(LICENCE_ID);
    expect(first).toContain('commercial software');
    expect(first).toMatch(/14-day trial/);
  });

  it('says the same thing in every manifest', () => {
    expect(JSON.parse(read('package.json')).license).toBe(LICENCE_ID);
    expect(JSON.parse(read('package-lock.json')).packages[''].license).toBe(LICENCE_ID);
    // The notices generator leaves out the project's own crates by this
    // prefix, so the identifier has to keep it.
    expect(LICENCE_ID.startsWith('LicenseRef-Ritaj')).toBe(true);
    expect(read('scripts/third-party-notices.mjs')).toContain('startsWith("LicenseRef-Ritaj")');
    const crates = readdirSync(`${root}/crates`).filter((d) => existsSync(`${root}/crates/${d}/Cargo.toml`));
    expect(crates.length).toBeGreaterThanOrEqual(14);
    for (const manifest of ['src-tauri/Cargo.toml', ...crates.map((d) => `crates/${d}/Cargo.toml`)]) {
      const text = read(manifest);
      expect(text, manifest).toContain(`license = "${LICENCE_ID}"`);
      // A proprietary crate that can be published by accident is a crate that
      // will be. corelens-probe declared MIT until 2026-09-18.
      expect(text, manifest).toContain('publish = false');
    }
  });

  // The page needs an engine that reads what it is written in (Safari 16.4
  // and later). A Mac older than the floor is told so by macOS; with no
  // floor declared it was let in and shown an empty window.
  it('says which macOS it needs', () => {
    const floor = JSON.parse(read('src-tauri/tauri.conf.json')).bundle.macOS?.minimumSystemVersion as string | undefined;
    expect(floor).toBeDefined();
    expect(Number(floor!.split('.')[0])).toBeGreaterThanOrEqual(11);
    expect(read('docs/INSTALL-MACOS.md')).toMatch(/macOS 11/);
  });

  it('installs the licence and the notices beside the application', () => {
    const bundle = JSON.parse(read('src-tauri/tauri.conf.json')).bundle;
    expect(bundle.resources).toMatchObject({
      '../LICENSE': 'LICENSE.txt',
      '../THIRD-PARTY-NOTICES.md': 'THIRD-PARTY-NOTICES.md',
    });
    expect(bundle.copyright).toBe(`© 2026 ${PUBLISHER}. All rights reserved.`);
    expect(bundle.publisher).toBe(PUBLISHER);
  });
});

describe('what Corelens is allowed to ship', () => {
  const notices = existsSync(`${root}/THIRD-PARTY-NOTICES.md`) ? read('THIRD-PARTY-NOTICES.md') : '';

  it('has notices at all, generated rather than written', () => {
    expect(notices).not.toBe('');
    expect(notices).toContain('scripts/third-party-notices.mjs');
  });

  it('reproduces licence texts, not just a list of names', () => {
    // A name list satisfies nobody: MIT asks for the notice itself to travel
    // with the binary.
    expect(notices).toContain('# Licence texts');
    expect(notices).toContain('Permission is hereby granted, free of charge');
    expect(notices).toContain('Apache License');
  });

  it('carries no licence that a proprietary build may not ship', () => {
    // The tables list one licence per row; a copyleft one with no permissive
    // alternative beside it would stop distribution outright.
    const rows = notices
      .split('\n')
      .filter((line) => /^\| \S/.test(line) && line.split('|').length >= 4)
      .map((line) => line.split('|')[3]!.trim());
    expect(rows.length).toBeGreaterThan(100);

    // GCC's runtime libraries are the one GPL allowed, and only with the
    // runtime library exception written into their licence.
    const gccRuntime = /^GPL-3\.0-or-later WITH GCC-exception-3\.1$/;
    const blocking = rows.filter(
      (l) => /\b(AGPL|SSPL|OSL|EUPL|CPAL)\b/i.test(l) || (/\bGPL-[23]/i.test(l) && !/ OR /i.test(l) && !gccRuntime.test(l)),
    );
    expect(blocking).toEqual([]);
    expect(notices).toContain('GCC RUNTIME LIBRARY EXCEPTION');
  });

  it('credits the Visio converter the Windows installer carries, with its source', () => {
    const packages = JSON.parse(read('scripts/visio/packages.json')) as {
      packages: { name: string; version: string; licence: string; source: string; take: string[] }[];
    };
    expect(packages.packages.length).toBeGreaterThan(5);
    for (const p of packages.packages) {
      const row = notices.split('\n').find((l) => l.startsWith(`| ${p.name} (Visio converter) | ${p.version} |`));
      expect(row, p.name).toBeDefined();
      expect(row).toContain(p.licence);
      expect(row).toContain(p.source);
      for (const t of p.take) expect(row).toContain(t.split('/').pop());
    }
    // The MPL's source offer names the exact source of each version.
    expect(notices).toMatch(/- \*\*libvisio \(Visio converter\) 0\.1\.12-1\*\* — https:\/\/repo\.msys2\.org\/mingw\/sources\/mingw-w64-libvisio-0\.1\.12-1\.src\.tar\.zst/);
    // And the LGPL library is said to be replaceable where it is installed.
    expect(notices).toContain('in the `visio` folder of the installation directory on Windows');
    for (const text of ['Mozilla Public License Version 2.0', 'UNICODE LICENSE V3', 'GNU LESSER GENERAL PUBLIC LICENSE', 'Jean-loup Gailly', 'Daniel Veillard', 'mingw-w64 project']) {
      expect(notices, text).toContain(text);
    }
  });

  it('ships no component under the Eclipse Public License', () => {
    // The layouts are the application's own; no layout engine is brought in.
    expect(notices).not.toContain('## Eclipse Public License 2.0 components');
    expect(notices).not.toMatch(/\bEPL-2\.0\b/);
    const lock = JSON.parse(read('package-lock.json')) as { packages: Record<string, { license?: string }> };
    const eclipse = Object.entries(lock.packages).filter(([, p]) => /\bEPL\b|Eclipse Public/i.test(p.license ?? '')).map(([name]) => name);
    expect(eclipse).toEqual([]);
  });

  it('says what is taken from a choice of licences without naming one licence for all', () => {
    const choices = notices.split('## Components offering a choice of licence')[1]?.split('\n## ')[0] ?? '';
    expect(choices).not.toBe('');
    expect(choices).not.toMatch(/otherwise\s+the\s+file-level\s+copyleft\s+EPL-2\.0/);
  });

  it('names the MPL components and where their source is', () => {
    // MPL-2.0 is copyleft per file: fine to link, and the source has to be
    // pointed at. Saying so is the whole obligation.
    expect(notices).toContain('Mozilla Public License 2.0 components');
    expect(notices).toMatch(/- \*\*cssparser [\d.]+\*\* — https:\/\//);
  });
});
