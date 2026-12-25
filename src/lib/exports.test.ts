import { describe, expect, it } from 'vitest';

import { buildMarkdownReport, pageFileNames, pngBytes, pngScale, PNG_MAX_PIXELS, PNG_MAX_SIDE, scaleText, slug } from './exports';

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

describe('the scale a page is drawn at for a PNG', () => {
  it('is the one asked for while the picture stays inside the bound', () => {
    expect(pngScale(1600, 900, 2)).toBe(2);
    expect(pngScale(1600, 900, 3)).toBe(3);
    // The largest page that still takes the scale asked for.
    expect(pngScale(8192, 4096, 2)).toBe(2);
  });

  // A page of a few thousand devices is some 8,000 units a side. Drawn at
  // twice that it passed what an engine gives a canvas; the file came out
  // empty and was reported as saved.
  it('comes down for a page too large, to the largest that fits', () => {
    const scale = pngScale(9000, 8000, 2);
    expect(scale).toBeLessThan(2);
    expect(scale).toBeGreaterThan(1);
    expect(9000 * scale * 8000 * scale).toBeLessThanOrEqual(PNG_MAX_PIXELS * 1.000001);
    // A little more would not fit.
    expect(9000 * (scale + 0.01) * 8000 * (scale + 0.01)).toBeGreaterThan(PNG_MAX_PIXELS);
  });

  it('holds the longer side as well as the area', () => {
    // Long and thin: well inside the area, and too wide at the scale asked.
    const scale = pngScale(20_000, 400, 3);
    expect(scale).toBeCloseTo(PNG_MAX_SIDE / 20_000, 6);
    // In whole pixels, as the canvas is made.
    expect(Math.floor(scale * 20_000)).toBeLessThanOrEqual(PNG_MAX_SIDE);
  });

  it('never raises the scale, and leaves a drawing with no size alone', () => {
    expect(pngScale(10, 10, 2)).toBe(2);
    expect(pngScale(0, 0, 2)).toBe(2);
  });

  it('is said rounded down, so a file is never called sharper than it is', () => {
    expect(scaleText(1.28)).toBe('1.2');
    expect(scaleText(1.999)).toBe('1.9');
    expect(scaleText(2)).toBe('2');
    expect(scaleText(0.357)).toBe('0.35');
  });
});

describe('the PNG a canvas gave', () => {
  it('is the bytes after the comma', () => {
    // The eight bytes every PNG starts with.
    const bytes = pngBytes('data:image/png;base64,iVBORw0KGgo=');
    expect([...bytes]).toEqual([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  });

  // What a canvas past the engine's size gives. It was decoded to no bytes,
  // written, and the status line said "Saved".
  it('is an error, naming the formats that work, when the canvas gave nothing', () => {
    expect(() => pngBytes('data:,')).toThrow(/PDF or SVG/);
    expect(() => pngBytes('')).toThrow(/nothing was written/);
    expect(() => pngBytes('data:image/png;base64,')).toThrow(/PDF or SVG/);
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

  it('writes its times the way the Times setting says', () => {
    // 2026-08-31T14:30:07Z, and a session that began an hour before.
    const at = Date.UTC(2026, 7, 31, 14, 30, 7);
    const event = {
      id: 'e1', projectId: 'p', sessionId: 's', timestampMs: at, objectType: 'node', objectId: 'n1', objectName: 'CORE-SW1',
      eventType: 'transition', previousStatus: 'healthy', currentStatus: 'down', probeType: 'icmp', target: '192.0.2.10', rttMs: null, message: 'no reply',
    } as never;
    const zulu = buildMarkdownReport({ ...base, events: [event], sessionStart: at - 3_600_000, sessionEnd: at, timeFormat: 'dtg-zulu' });
    expect(zulu).toContain('| Session started | 311330:07Z AUG 26 |');
    expect(zulu).toContain('| Session ended | 311430:07Z AUG 26 |');
    expect(zulu).toContain('| 311430:07Z AUG 26 | node CORE-SW1 | healthy → down |');
    expect(zulu).toMatch(/\| Report generated \| \d{6}:\d{2}Z [A-Z]{3} \d{2} \|/);
    // The 12-hour clock, in the machine's own zone.
    const twelve = buildMarkdownReport({ ...base, events: [event], sessionStart: at, sessionEnd: null, timeFormat: 'local-12' });
    expect(twelve).toMatch(/\| Session started \| \d{4}-\d{2}-\d{2} \d{1,2}:\d{2}:07 (AM|PM) \|/);
    expect(twelve).toContain('| Session ended | still running or not recorded |');
    // Told nothing, a date and a 24-hour clock.
    expect(buildMarkdownReport({ ...base, sessionStart: at })).toMatch(/\| Session started \| \d{4}-\d{2}-\d{2} \d{2}:\d{2}:07 \|/);
  });
});
