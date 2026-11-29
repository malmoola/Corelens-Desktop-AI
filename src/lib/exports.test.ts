import { describe, expect, it } from 'vitest';

import { buildMarkdownReport, joinPath, pageFileNames, slug } from './exports';

describe('joinPath', () => {
  it('joins a POSIX folder', () => {
    expect(joinPath('/home/me/exports', 'a.corelens')).toBe('/home/me/exports/a.corelens');
  });

  it('does not double the separator when the folder already ends with one', () => {
    expect(joinPath('/home/me/exports/', 'a.corelens')).toBe('/home/me/exports/a.corelens');
  });

  it('uses a backslash for a Windows folder', () => {
    // The picker returns native paths, and mixing separators produces a path
    // that looks right and does not exist.
    expect(joinPath('C:\\Users\\me\\Exports', 'a.corelens')).toBe('C:\\Users\\me\\Exports\\a.corelens');
    expect(joinPath('C:\\Users\\me\\Exports\\', 'a.corelens')).toBe('C:\\Users\\me\\Exports\\a.corelens');
  });

  it('treats a UNC path as a Windows path', () => {
    expect(joinPath('\\\\server\\share\\exports', 'a.corelens')).toBe(
      '\\\\server\\share\\exports\\a.corelens',
    );
  });
});

describe('a file name for each page of an export', () => {
  // A page's file was named from the letters a-z and the digits of its
  // name, and from nothing else: pages named in another script all came to
  // the same name, as did 'Core' and 'core!', and in an export folder each
  // was written over the one before. Three pages rendered, one file left.
  it('gives no two pages the same name', () => {
    for (const pages of [['核心', '接入', 'الرئيسية'], ['Core', 'core!', 'CORE'], ['Edge', 'Edge', 'Edge 2', 'Edge'], ['Page', 'page 1', '页']]) {
      const names = pageFileNames('Site A', pages, 'svg');
      expect(new Set(names).size, names.join(' ')).toBe(pages.length);
      expect(names.every((n) => n.startsWith('site-a-') && n.endsWith('.svg'))).toBe(true);
    }
  });

  it('names a page by its own name where that is enough, and by its place where it has no letter to go by', () => {
    expect(pageFileNames('Site A', ['Core', 'Access'], 'png')).toEqual(['site-a-core.png', 'site-a-access.png']);
    expect(pageFileNames('Site A', ['Core', '核心', 'Core'], 'svg')).toEqual(['site-a-core.svg', 'site-a-page-2.svg', 'site-a-core-2.svg']);
    expect(pageFileNames('Site A', ['Only'], 'svg')).toEqual(['site-a-diagram.svg']);
  });
});

describe('slug', () => {
  it('makes a filename out of a project name', () => {
    expect(slug('Sample — Branch office validation')).toBe('sample-branch-office-validation');
  });

  it('never returns an empty name', () => {
    // An empty filename would produce a path ending in a separator.
    expect(slug('!!!')).toBe('project');
    expect(slug('')).toBe('project');
  });
});

describe('the Markdown report', () => {
  const meta = { id: 'p', name: 'Lab', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 0, updatedAt: 0, archived: false };
  const base = { meta, events: [], counts: { healthy: 1, warning: 0, down: 0, unknown: 0, disabled: 0, maintenance: 0 }, nodeCount: 1, linkCount: 0, sessionStart: null, sessionEnd: null };

  it("embeds each page's drawing as an image in the one file", () => {
    const svg = '<svg xmlns="http://www.w3.org/2000/svg"><text>CORE-SW1 — é</text></svg>';
    const md = buildMarkdownReport({ ...base, diagrams: [{ name: 'Core', svg }, { name: 'Branch [2]', svg }] });
    expect(md).toContain('## Diagrams');
    expect(md).toContain('### Core');
    const images = [...md.matchAll(/!\[([^\]]*)\]\(data:image\/svg\+xml;base64,([A-Za-z0-9+/=]+)\)/g)];
    expect(images.map((m) => m[1])).toEqual(['Core', 'Branch  2 ']);
    const decoded = new TextDecoder().decode(Uint8Array.from(atob(images[0]![2]!), (c) => c.charCodeAt(0)));
    expect(decoded).toBe(svg);
  });

  it('leaves the section out when there is nothing to draw', () => {
    expect(buildMarkdownReport(base)).not.toContain('## Diagrams');
  });
});
