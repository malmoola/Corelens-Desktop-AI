import { describe, expect, it } from 'vitest';

import { compareVersions, decideWhatsNew, releaseNoteBlocks, releaseNotesFor, versionParts } from './whatsNew';
import notes from '../../docs/RELEASE-NOTES.md?raw';
import pkg from '../../package.json';

describe('versions', () => {
  it('reads a version into its numbers, and refuses what is not one', () => {
    expect(versionParts('2.22.16')).toEqual([2, 22, 16]);
    expect(versionParts('0')).toEqual([0]);
    expect(versionParts('2.23.0-beta.1')).toEqual([2, 23, 0]);
    expect(versionParts('dev (browser)')).toBeNull();
    expect(versionParts('')).toBeNull();
  });

  it('compares by number, not by text', () => {
    expect(compareVersions([2, 9, 0], [2, 22, 16])).toBeLessThan(0);
    expect(compareVersions([2, 22, 16], [2, 22, 16])).toBe(0);
    expect(compareVersions([2, 22], [2, 22, 0])).toBe(0);
    expect(compareVersions([0], [2, 22, 16])).toBeLessThan(0);
    expect(compareVersions([3], [2, 99, 99])).toBeGreaterThan(0);
  });
});

describe('whether to offer the notes', () => {
  it('a first install shows nothing and keeps the version', () => {
    expect(decideWhatsNew(undefined, '2.22.16')).toEqual({ show: false, record: true });
    expect(decideWhatsNew('', '2.22.16')).toEqual({ show: false, record: true });
  });

  it('a copy installed before the markers, marked "0", shows them once', () => {
    expect(decideWhatsNew('0', '2.22.16')).toEqual({ show: true, record: true });
    // The version is then kept, and the next start is quiet.
    expect(decideWhatsNew('2.22.16', '2.22.16')).toEqual({ show: false, record: false });
  });

  it('an upgrade shows them; a copy put back to an older version does not', () => {
    expect(decideWhatsNew('2.9.0', '2.22.16')).toEqual({ show: true, record: true });
    expect(decideWhatsNew('2.23.0', '2.22.16')).toEqual({ show: false, record: true });
  });

  it('a value that cannot be read offers nothing; a running version that is not one does nothing', () => {
    expect(decideWhatsNew('rubbish', '2.22.16')).toEqual({ show: false, record: true });
    expect(decideWhatsNew('0', 'dev (browser)')).toEqual({ show: false, record: false });
  });
});

describe('the section for a version', () => {
  const sample = [
    '# Release notes',
    '',
    '## 2.10.1 — 2026-10-20',
    '',
    'Not this one.',
    '',
    '## 2.1.0 — 2026-09-01',
    '',
    '**New: an invented feature**',
    '- **A bullet wrapped over',
    '  two lines.** And more.',
    '- Another.',
    '',
    '## 2.0.9 — 2026-08-01',
    '',
    'Older.',
  ].join('\n');

  it('is the text under its heading, up to the next one', () => {
    const s = releaseNotesFor(sample, '2.1.0');
    expect(s).toEqual({
      version: '2.1.0',
      date: '2026-09-01',
      body: '**New: an invented feature**\n- **A bullet wrapped over two lines.** And more.\n- Another.',
    });
  });

  it('does not take a version for a longer one that starts the same', () => {
    expect(releaseNotesFor(sample, '2.10')).toBeNull();
    expect(releaseNotesFor(sample, '2.1')).toBeNull();
    expect(releaseNotesFor(sample, '2.10.1')?.body).toBe('Not this one.');
  });

  it('is null for a version the notes do not have', () => {
    expect(releaseNotesFor(sample, '9.9.9')).toBeNull();
  });

  it('a wrapped bullet is drawn as one bullet', () => {
    const blocks = releaseNoteBlocks(releaseNotesFor(sample, '2.1.0')!);
    expect(blocks).toEqual([
      { kind: 'paragraph', text: '**New: an invented feature**' },
      { kind: 'bullet', text: '**A bullet wrapped over two lines.** And more.' },
      { kind: 'bullet', text: 'Another.' },
    ]);
  });

  it('the notes compiled in have a section for the version being built', () => {
    const s = releaseNotesFor(notes, pkg.version);
    expect(s, `docs/RELEASE-NOTES.md has no "## ${pkg.version}" section`).not.toBeNull();
    expect(s!.body.length).toBeGreaterThan(0);
    expect(s!.date).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(releaseNoteBlocks(s!).length).toBeGreaterThan(0);
  });
});
