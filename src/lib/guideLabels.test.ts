import { describe, expect, it } from 'vitest';

import { en } from '../i18n/en';
import { helpSections, searchHelp, type HelpBlock, type HelpSection } from './helpDoc';
import guide from '../../docs/USER_GUIDE.md?raw';
import security from '../../docs/SECURITY-OVERVIEW.md?raw';
import hosts from '../../resources/hosts.json';

/**
 * The guide's sections that name what a person clicks, ticks or reads in
 * the window. In these, bold is kept for the window's own words, so every
 * bold phrase must be text the window shows: a button, a field, a heading
 * or a choice in the English catalogue. A label renamed in the app and not
 * in the guide fails here rather than sending someone to look for a button
 * that is not there.
 */
const LABELLED = [
  'What Corelens needs',
  'Quick start',
  'Workspaces',
  'AI chat: turning it on, and what a question sends',
  'What Ask AI does without asking, and what waits for you',
  'Investigations: how an assistant connected through MCP reaches a device',
  'AI providers, models and what an answer costs',
  'Local only',
  'Connect an AI assistant (MCP)',
  'Diagnose network',
  'Your documents and runbooks',
  'The welcome and the guided tours',
  'The licence',
  'The ledger',
  'When something goes wrong',
  'Install for a whole organization',
  'Compare a backup with the device now',
];


/** Every bold run in a piece of guide text. */
function bold(text: string): string[] {
  return [...text.matchAll(/\*\*([^*]+)\*\*/g)].map((m) => m[1]!);
}

function blockText(block: HelpBlock): string[] {
  switch (block.kind) {
    case 'heading':
    case 'paragraph':
    case 'bullet':
    case 'number':
    case 'quote':
      return [block.text];
    case 'table':
      return [...block.head, ...block.rows.flat()];
    default:
      return [];
  }
}

/** Every string the English catalogue holds, plural forms included. */
const shown = new Set(
  Object.values(en).flatMap((v) => (typeof v === 'string' ? [v] : Object.values(v as Record<string, string>))),
);

/**
 * A bold phrase as labels: `**Settings** → **AI**` is two. A lead-in that
 * ends a sentence or introduces one (`**Open a sample.**`, `**Mac:**`) is
 * the guide's own heading for what follows, not a label.
 */
function labels(section: HelpSection): string[] {
  return section.blocks
    .flatMap(blockText)
    .flatMap(bold)
    .flatMap((b) => b.split('→'))
    .map((b) => b.replace(/\s+/g, ' ').trim())
    .filter((b) => b && !/[.:]$/.test(b));
}

describe('the labels the guide names', () => {
  const sections = helpSections(guide);
  const byTitle = new Map(sections.map((s) => [s.title, s]));

  it('has every section this test reads', () => {
    for (const title of LABELLED) expect(byTitle.has(title), title).toBe(true);
  });

  it('names only what the window shows', () => {
    const missing: string[] = [];
    let checked = 0;
    for (const title of LABELLED) {
      for (const label of labels(byTitle.get(title)!)) {
        checked += 1;
        if (!shown.has(label)) missing.push(`${title}: ${label}`);
      }
    }
    expect(checked).toBeGreaterThan(100);
    expect(missing).toEqual([]);
  });

  // Help joins a paragraph's wrapped lines but takes a list item's lines
  // apart, so bold opened on one line of an item and closed on the next
  // would show its asterisks.
  it('closes every bold where Help reads it', () => {
    const open: string[] = [];
    for (const title of LABELLED) {
      for (const text of byTitle.get(title)!.blocks.flatMap(blockText)) {
        if ((text.match(/\*\*/g)?.length ?? 0) % 2) open.push(`${title}: ${text}`);
      }
    }
    expect(open).toEqual([]);
  });

  it('lets Help find each of these sections by its title', () => {
    for (const title of LABELLED) {
      expect(searchHelp(sections, title).map((s) => s.title), title).toContain(title);
    }
  });

  it('finds the AI sections by the words a person would search for', () => {
    const found = (q: string) => searchHelp(sections, q).map((s) => s.title);
    expect(found('local only')).toContain('Local only');
    expect(found('MCP')).toContain('Connect an AI assistant (MCP)');
    expect(found('runbook')).toContain('Your documents and runbooks');
    expect(found('fix plan')).toContain('Diagnose network');
    expect(found('cost')).toContain('AI providers, models and what an answer costs');
    expect(found('investigation')).toContain('Investigations: how an assistant connected through MCP reaches a device');
    expect(found('approval')).toContain('What Ask AI does without asking, and what waits for you');
    expect(found('silent')).toContain('Install for a whole organization');
    expect(found('log')).toContain('When something goes wrong');
  });

  // How SSH is switched on for a Windows server, and off again, is a
  // section of its own that Help lists and finds, with each command whole.
  it('gives the commands that switch SSH on for a Windows server, and off again', () => {
    const title = 'Windows servers: switching SSH on';
    const found = (q: string) => searchHelp(sections, q).map((s) => s.title);
    expect(byTitle.has(title)).toBe(true);
    for (const q of [title, 'OpenSSH', 'sshd', 'Run as administrator']) expect(found(q), q).toContain(title);
    const code = byTitle.get(title)!.blocks.flatMap((b) => (b.kind === 'code' ? b.lines : []));
    for (const command of [
      'Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0',
      'Start-Service sshd',
      'Set-Service -Name sshd -StartupType Automatic',
      'Get-NetFirewallRule -Name *OpenSSH-Server* | Select-Object Name, Enabled, Direction, Action',
      'New-NetFirewallRule -Name OpenSSH-Server-In-TCP -DisplayName "OpenSSH Server (sshd)" -Enabled True -Direction Inbound -Protocol TCP -Action Allow -LocalPort 22',
      'New-ItemProperty -Path "HKLM:\\SOFTWARE\\OpenSSH" -Name DefaultShell -Value "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe" -PropertyType String -Force',
      'Get-Service sshd | Select-Object Status, StartType',
      'Get-WindowsCapability -Online -Name OpenSSH.Server* | Select-Object Name, State',
      '([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)',
      'whoami /groups | findstr /i "High Mandatory Administrators"',
      'ssh EXAMPLE\\\\name@server.example.net',
      'Remove-ItemProperty -Path "HKLM:\\SOFTWARE\\OpenSSH" -Name DefaultShell',
      'Stop-Service sshd',
      'Remove-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0',
      'Remove-NetFirewallRule -Name OpenSSH-Server-In-TCP',
      'Remove-Item -Recurse -Force C:\\ProgramData\\ssh',
      'Set-Service -Name sshd -StartupType Disabled',
      'Set-Service -Name sshd -StartupType Manual',
      'Test-NetConnection server.example.net -Port 22',
    ]) {
      expect(code, command).toContain(command);
    }
    // The inspector and a plan's card send the person to it by its title.
    expect(en['windowsServer.guide']).toContain(title);
    expect(en['plan.closeAccess']).toContain(title);
  });

  it('says how WinRM is chosen for a server and its certificate compared', () => {
    const title = 'Windows servers: WinRM';
    expect(searchHelp(sections, 'WinRM').map((s) => s.title)).toContain(title);
    const code = byTitle.get(title)!.blocks.flatMap((b) => (b.kind === 'code' ? b.lines : []));
    expect(code.join('\n')).toContain('Get-ChildItem Cert:\\LocalMachine\\My');
    const text = guide.replace(/\s+/g, ' ');
    for (const label of [en['windowsWay.label'], en['windowsWay.https'], en['windowsWay.http'], en['windowsServer.connect']]) expect(text).toContain(`**${label}**`);
  });

  it('says that local only stops the bridge, in the guide and in Settings', () => {
    const text = guide.replace(/\s+/g, ' ');
    expect(text).toMatch(/It also turns the AI bridge off/);
    expect(en['aiSettings.localOnlyNote']).toMatch(/AI bridge is off/);
    expect(en['aiSettings.localOnlyNote']).not.toMatch(/is separate/);
  });
});

describe('the security overview', () => {
  const fixed = hosts.fixed.flatMap((h) => h.hosts);

  it('names every fixed host the application can contact', () => {
    const missing = fixed.filter((h) => !security.includes(h));
    expect(missing).toEqual([]);
  });

  it('names no host the list does not class', () => {
    const named = [...security.matchAll(/`((?:\*\.)?[a-z0-9-]+(?:\.[a-z0-9-]+)+|localhost|127\.0\.0\.1|::1)`/g)].map((m) => m[1]!);
    const known = new Set([
      ...fixed,
      ...hosts.runtime.flatMap((h) => h.hosts),
      // Described, not listed: built from a person's input or a platform's own.
      '<account>.snowflakecomputing.com',
      'go.microsoft.com',
    ]);
    const unknown = named.filter((n) => !known.has(n) && !n.includes('<') && !/\.(md|json|exe)$/.test(n));
    expect(unknown).toEqual([]);
  });

  it('describes the hosts built at run time instead of listing them', () => {
    expect(security).toMatch(/Hosts built at run time/);
    expect(hosts.runtime.some((h) => h.hosts.length === 0)).toBe(true);
  });

  it('names only what the window shows in bold', () => {
    const missing = [...security.matchAll(/\*\*([^*]+)\*\*/g)]
      .map((m) => m[1]!.replace(/\s+/g, ' ').trim())
      .filter((b) => !/[.:]$/.test(b) && !shown.has(b) && !/^\d\. /.test(b) && !/^(The limits|A key change after a discard is a declared break|Crash reports and problem reports are not sent|A copy that updates itself carries a read-only download pass|The platform has diagnostics of its own|Redaction|The vault and the keychain|Local only)$/.test(b));
    expect(missing).toEqual([]);
  });

  // The licence covers the whole application: no copy is set apart as the
  // publisher's, and the check is said to stay on this computer.
  it('describes the licence as the application checks it', () => {
    const text = security.replace(/\s+/g, ' ');
    expect(text).not.toMatch(/publisher.s copy/i);
    expect(text).toMatch(/with no network call/);
    expect(text).toMatch(/14-day trial/);
    expect(text).toMatch(/Corelens is read-only/);
  });

  it('names no price, tier or internal reference', () => {
    expect(security).not.toMatch(/\b(price|pricing|paid|subscription|tier)\b/i);
    expect(security).not.toMatch(/(?<![\w-])(LT|D)-[0-9]{1,4}\b/);
  });
});
