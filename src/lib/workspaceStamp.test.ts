import { describe, expect, it } from 'vitest';
import { importNotes, importOrigin, readStamp, readWorkspaces, sameNamed, UNASSIGNED } from './workspaces';

const tree = readWorkspaces({
  workspaces: [
    { id: UNASSIGNED, name: 'Unassigned' },
    { id: 'w1', name: 'Example Customer' },
    { id: 'w2', name: 'Other Customer' },
  ],
  placement: {},
});

describe('the workspace an export carries', () => {
  it('is none for a file from before workspaces', () => {
    expect(readStamp(undefined)).toBeNull();
    expect(readStamp(null)).toBeNull();
  });

  it('is read towards the stricter side where it cannot be read', () => {
    expect(readStamp('x')).toEqual({ name: null, localOnly: true, assistants: false });
    expect(readStamp({ name: '  A  ' })).toEqual({ name: 'A', localOnly: true, assistants: false });
    expect(readStamp({ localOnly: true, assistants: true })).toEqual({ name: null, localOnly: true, assistants: false });
    expect(readStamp({ name: 'a\u0007b', localOnly: false, assistants: 'yes' })).toEqual({ name: null, localOnly: false, assistants: false });
    expect(readStamp({ name: 'B', localOnly: false, assistants: true })).toEqual({ name: 'B', localOnly: false, assistants: true });
  });

  it('proposes the workspace of the same name, ignoring case, and never Unassigned by name', () => {
    expect(sameNamed(tree, ' example customer ')?.id).toBe('w1');
    expect(sameNamed(tree, 'Unassigned')).toBeNull();
    expect(sameNamed(tree, null)).toBeNull();
    expect(sameNamed(tree, 'Nobody')).toBeNull();
  });
});

describe('what the import question says', () => {
  const localOnly = { name: 'Example Customer', localOnly: true, assistants: false };
  const open = { name: 'Example Customer', localOnly: false, assistants: true };

  it('says a local-only project makes its workspace local only, and never lands as not local only', () => {
    const notes = importNotes(localOnly, {}, false);
    expect(notes).toContain('madeLocalOnly');
    expect(notes).not.toContain('notLocalOnly');
  });

  it('says assistants are kept out where they were', () => {
    const notes = importNotes({ ...localOnly, localOnly: false }, { mcpAllowed: '1' }, false);
    expect(notes).toEqual(['keptAssistantsOut', 'notLocalOnly']);
  });

  it('relaxes nothing for a project from a laxer workspace', () => {
    expect(importNotes(open, { aiLocalOnly: '1' }, false)).toEqual([]);
    expect(importNotes(open, { mcpAllowed: '1' }, false)).toEqual(['notLocalOnly', 'assistantsIn']);
  });

  it('says a file from before workspaces holds nothing, and what the choice allows', () => {
    expect(importNotes(null, { mcpAllowed: '1' }, false)).toEqual(['noStamp', 'notLocalOnly', 'assistantsIn']);
    expect(importNotes(null, {}, true)).toEqual(['noStamp', 'appLocalOnly']);
  });

  it('says when what the workspace allows could not be read', () => {
    expect(importNotes(localOnly, null, false)).toEqual(['settingsUnknown']);
  });
});

describe('where several imported projects come from', () => {
  const open = { name: 'Example Customer', localOnly: false, assistants: true };
  const closed = { name: 'Other Customer', localOnly: true, assistants: false };

  it('is the one workspace they all name', () => {
    expect(importOrigin([open, { ...open }])).toEqual({ stamp: open, mixed: false, unstamped: 0 });
    expect(importOrigin([])).toEqual({ stamp: null, mixed: false, unstamped: 0 });
  });

  it('is nowhere for files that are all from before workspaces', () => {
    expect(importOrigin([null, null])).toEqual({ stamp: null, mixed: false, unstamped: 2 });
  });

  it('is mixed where a file from before workspaces comes first, and counts it', () => {
    // The first file names no workspace: the one named is not "the first".
    expect(importOrigin([null, open])).toEqual({ stamp: open, mixed: true, unstamped: 1 });
  });

  it('carries the strictest of what the files say, since each is held to its own', () => {
    expect(importOrigin([open, closed])).toEqual({ stamp: { name: 'Example Customer', localOnly: true, assistants: false }, mixed: true, unstamped: 0 });
    expect(importOrigin([open, null, { ...open, name: 'Third Customer', assistants: false }]).stamp).toEqual({ name: 'Example Customer', localOnly: false, assistants: false });
  });
});
