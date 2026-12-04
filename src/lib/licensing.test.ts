import { existsSync, readFileSync } from 'fs';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

/**
 * The licence promises, checked rather than trusted.
 *
 * Corelens is proprietary and free to use. Two things follow that are easy to
 * break by accident and expensive to break in public: a manifest quietly
 * claiming a different licence, and a dependency arriving under a licence that
 * a proprietary build may not ship. Both are one commit away at any time, so
 * neither is left to memory.
 */
const root = fileURLToPath(new URL('../..', import.meta.url));
const read = (p: string) => readFileSync(`${root}/${p}`, 'utf8');

const LICENCE_ID = 'LicenseRef-Ritaj-Free-Proprietary';
const PUBLISHER = 'Ritaj LLC';
/** The publisher's public page for this product: the licence, the notices,
 *  the privacy policy and where to ask. */
const REPOSITORY = 'github.com/Ritaj-LLC/corelens-desktop-ai-public';
/** Where the source is kept, which the public cannot open. */
const SOURCE = 'malmoola/Corelens-Desktop-AI';
/** Where a copy asks whether there is a newer release. */
const UPDATES = 'https://updates.ritajit.com/corelens-desktop-ai/latest.json';

describe('what Corelens says its own licence is', () => {
  it('ships a LICENSE file carrying the terms', () => {
    const licence = read('LICENSE');
    expect(licence).toContain('free of charge');
    expect(licence).toContain(PUBLISHER);
    expect(licence).toContain(`© 2026 ${PUBLISHER}. All rights reserved.`);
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
      'sidecar/pyproject.toml',
      'src-tauri/Cargo.toml',
      'crates/corelens-catalog/Cargo.toml',
      'crates/corelens-collect/Cargo.toml',
      'crates/corelens-discover/Cargo.toml',
      'crates/corelens-formats/Cargo.toml',
      'crates/corelens-meraki/Cargo.toml',
      'crates/corelens-path/Cargo.toml',
      'crates/corelens-probe/Cargo.toml',
      'crates/corelens-topology/Cargo.toml',
      'crates/corelens-mcp/Cargo.toml',
      'crates/corelens-diagnose/Cargo.toml',
      'crates/corelens-macos/Cargo.toml',
      'crates/corelens-licence/Cargo.toml',
      'crates/corelens-licence-issuer/Cargo.toml',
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
      'src-tauri/tauri.store.conf.json',
      'src/components/TopBar.tsx',
      'src/components/EmptyState.tsx',
      'src/components/SettingsView.tsx',
      'src/i18n/en.ts',
      'docs/PRIVACY.md',
      'docs/USER_GUIDE.md',
      'docs/INSTALL-WINDOWS.md',
      'docs/INSTALL-MACOS.md',
      'docs/AI-CHAT.md',
      'docs/DIAGNOSE.md',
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
    expect(policy).toMatch(/a pass built into the application/);
    expect(read('src/components/TopBar.tsx').replace(/\s+/g, ' ')).not.toMatch(/release on GitHub|never contacts a server of its own/);
    expect(read('docs/USER_GUIDE.md').replace(/\s+/g, ' ')).not.toMatch(/GitHub Releases page|why GitHub could not be reached/);
  });

  it('lets anyone pass it on, which is the point of it', () => {
    const licence = read('LICENSE');
    expect(licence).toMatch(/YOU MAY PASS IT ON/i);
    expect(licence).toContain('unchanged');
    expect(licence).toContain('do not charge for it');
    // And still reserves what it reserves.
    expect(licence).toMatch(/may not[\s\S]*sell Corelens/i);
    expect(licence).toMatch(/derivative works/i);
  });

  // Two copies, one licence: the publisher's own copy is free and may be
  // passed on; the Mac App Store edition is sold and may not. Each has to
  // be told which it is, in the licence and in About.
  it('says which copy is free and which is sold', () => {
    const licence = read('LICENSE').replace(/\s+/g, ' ');
    expect(licence).toContain('THE COPY FROM THE PUBLISHER IS FREE');
    expect(licence).toContain('THE MAC APP STORE EDITION IS SOLD');
    expect(licence).toContain('Licensed Application End User License Agreement');
    expect(licence).toContain('a copy from the App Store may not be passed on');
    // Passing on is said of the publisher's copy, not of every copy.
    expect(licence).toMatch(/YOU MAY PASS IT ON You may give the copy from the publisher to anyone/);
    // And neither copy has a key, an activation or a registration.
    expect(licence.match(/no licence key, no activation/gi)?.length).toBe(2);
    const about = read('src/components/TopBar.tsx').replace(/\s+/g, ' ');
    expect(about).toContain('This copy came from the Mac App Store.');
    expect(about).toContain('It is not to be passed on.');
    expect(about).toContain('Corelens is free.');
  });

  it('claims no trademark on the name', () => {
    // The ™ reached the installer's licence page, asserting a mark that is not
    // owned, on a name an established company already uses.
    for (const f of ['LICENSE', 'README.md', 'src/components/TopBar.tsx']) {
      expect(read(f), f).not.toContain('™');
    }
    // The sentence wraps in the file, so match it the way it is written.
    expect(read('LICENSE').replace(/\s+/g, ' ')).toContain('is not claimed as a trademark');
  });

  it('says the same thing in every manifest', () => {
    expect(JSON.parse(read('package.json')).license).toBe(LICENCE_ID);
    for (const manifest of [
      'src-tauri/Cargo.toml',
      'crates/corelens-probe/Cargo.toml',
      'crates/corelens-discover/Cargo.toml',
      'crates/corelens-meraki/Cargo.toml',
      'crates/corelens-formats/Cargo.toml',
      'crates/corelens-mcp/Cargo.toml',
      'crates/corelens-diagnose/Cargo.toml',
      'crates/corelens-macos/Cargo.toml',
      'crates/corelens-licence/Cargo.toml',
      'crates/corelens-licence-issuer/Cargo.toml',
    ]) {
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

    const blocking = rows.filter(
      (l) => /\b(AGPL|SSPL|OSL|EUPL|CPAL)\b/i.test(l) || (/\bGPL-[23]/i.test(l) && !/ OR /i.test(l)),
    );
    expect(blocking).toEqual([]);
  });

  it('names the MPL components and where their source is', () => {
    // MPL-2.0 is copyleft per file: fine to link, and the source has to be
    // pointed at. Saying so is the whole obligation.
    expect(notices).toContain('Mozilla Public License 2.0 components');
    expect(notices).toMatch(/- \*\*cssparser [\d.]+\*\* — https:\/\//);
  });
});
