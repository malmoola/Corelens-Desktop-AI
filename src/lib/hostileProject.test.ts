/**
 * A project file comes from somebody else's machine. Whatever is in it, it
 * is read into a document or refused; it changes nothing outside that
 * document, and no text in it becomes markup in anything exported from it.
 */
import { describe, expect, it } from 'vitest';

import { parseProjectPackage } from '../state/store';
import { interactiveHtml } from './htmlExport';
import { migrateDocument } from './migrate';
import { inlinePieces, noteBlocks } from './noteMarkdown';

const WHOLE = JSON.stringify({
  meta: { id: 'p', name: 'Lab', createdAt: '2026-01-01T00:00:00Z', updatedAt: '2026-01-01T00:00:00Z' },
  documentVersion: 1,
  document: {
    activePageId: 'pg',
    pages: [{
      id: 'pg', name: 'Core',
      nodes: [
        { id: 'a', type: 'device', position: { x: 0, y: 0 }, data: { label: 'CORE-SW1', addresses: [{ id: 'x', address: '192.0.2.1' }] } },
        { id: 'n', type: 'note', position: { x: 9, y: 9 }, data: { body: '# One\n- [ ] two\n[three](https://example.test)' } },
      ],
      edges: [{ id: 'e', source: 'a', target: 'collapsed:n', data: {} }],
      canvas: { layers: [] },
    }],
    probes: [{ id: 'pr', objectId: 'e', kind: 'icmp' }],
    ipam: { reservations: [{ address: '192.0.2.9', note: '' }] },
  },
});

/** The same numbers each time. */
function dice(seed: number) {
  let s = seed;
  return (below: number) => {
    s = (Math.imul(s, 1103515245) + 12345) >>> 0;
    return (s >>> 8) % below;
  };
}

const ODD = ['null', '[]', '{}', '-1', '1e999', '"\\u0000"', 'true', '""', '{"__proto__":{"polluted":1}}', '[[[[]]]]'];

describe('a project file nobody can vouch for', () => {
  it('is read or refused, and never takes long over it, however it is damaged', () => {
    const roll = dice(7);
    const values = [...WHOLE.matchAll(/"[^"]*"(?!:)|\[\]|\{\}|\b\d+\b/g)];
    let read = 0;
    for (let i = 0; i < 3000; i += 1) {
      let text = WHOLE;
      if (i % 3 === 0) {
        const at = roll(text.length);
        text = text.slice(0, at) + text.slice(at + roll(30));
      } else {
        const v = values[roll(values.length)]!;
        text = text.slice(0, v.index) + ODD[roll(ODD.length)]! + text.slice(v.index + v[0].length);
      }
      const began = performance.now();
      try {
        migrateDocument(parseProjectPackage(text).document);
        read += 1;
      } catch (e) {
        expect(e).toBeInstanceOf(Error);
      }
      expect(performance.now() - began, text).toBeLessThan(2000);
    }
    expect(read, 'damage that leaves a project readable is tried too').toBeGreaterThan(200);
    expect(({} as Record<string, unknown>).polluted).toBeUndefined();
  });

  it('cannot reach what every object shares', () => {
    const text = WHOLE
      .replace('"document":{', '"__proto__":{"polluted":1},"document":{"__proto__":{"polluted":1},"constructor":{"prototype":{"polluted":1}},');
    const { doc } = migrateDocument(parseProjectPackage(text).document);
    expect(doc.pages).toHaveLength(1);
    expect(({} as Record<string, unknown>).polluted).toBeUndefined();
    expect(([] as unknown as Record<string, unknown>).polluted).toBeUndefined();
  });

  it('puts no markup of its own in a note or an exported page', () => {
    const nasty = '"><img src=x onerror=alert(1)><script>alert(2)</script>';
    // A note is pieces of text, each shown as text: markup is a word in it.
    const pieces = noteBlocks(nasty).flatMap((b) => ('text' in b ? inlinePieces(b.text) : []));
    expect(pieces.map((p) => p.text).join('')).toBe(nasty);
    const html = interactiveHtml(nasty, nasty, [{
      name: nasty,
      svg: '<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"></svg>',
      devices: [{ id: nasty, label: nasty, type: nasty, status: nasty, addresses: [nasty], facts: [[nasty, nasty]] }],
    }], new Date(0));
    expect(html).not.toContain('<img src=x');
    expect(html).not.toContain('<script>alert');
    expect(html.match(/<script/g)).toHaveLength(2);
  });
});
