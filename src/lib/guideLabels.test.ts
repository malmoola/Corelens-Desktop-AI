import { describe, expect, it } from 'vitest';

import { en } from '../i18n/en';
import { helpSections, searchHelp, type HelpBlock, type HelpSection } from './helpDoc';
import guide from '../../docs/USER_GUIDE.md?raw';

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
  'AI chat: turning it on, and what a question sends',
  'Investigations: how the chat or an assistant reaches a device',
  'AI providers, models and what an answer costs',
  'Local only',
  'Connect an AI assistant (MCP)',
  'Diagnose network',
  'Your documents and runbooks',
  'When something goes wrong',
  'Install for a whole organization',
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
    expect(found('investigation')).toContain('Investigations: how the chat or an assistant reaches a device');
    expect(found('silent')).toContain('Install for a whole organization');
    expect(found('log')).toContain('When something goes wrong');
  });

  it('says that local only stops the bridge, in the guide and in Settings', () => {
    const text = guide.replace(/\s+/g, ' ');
    expect(text).toMatch(/It also turns the AI bridge off/);
    expect(en['aiSettings.localOnlyNote']).toMatch(/AI bridge is off/);
    expect(en['aiSettings.localOnlyNote']).not.toMatch(/is separate/);
  });
});
