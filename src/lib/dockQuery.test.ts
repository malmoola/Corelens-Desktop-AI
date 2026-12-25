import { describe, expect, it } from 'vitest';

import { dockRowMatches, parseDockQuery, type DockRow } from './dockQuery';

const row: DockRow = { kind: 'node', name: 'DIST-1', target: '192.0.2.11', type: 'distribution-switch', typeName: 'Distribution switch', status: 'unknown', tags: [] };
const finds = (query: string) => dockRowMatches(row, parseDockQuery(query));

describe('the dock\'s filter over a type shown in words', () => {
  it('finds it by the words in the column and by the name it is kept under', () => {
    for (const query of ['distribution switch', 'type:distribution-switch', 'type:switch', 'distribution-switch', 'dist-1']) expect(finds(query), query).toBe(true);
    expect(finds('type:router')).toBe(false);
    expect(finds('-type:distribution')).toBe(false);
  });
});
