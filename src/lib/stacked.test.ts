import { describe, expect, it } from 'vitest';

import { glyphMarkup } from './glyphSvg';
import { drawsStacked } from './stacked';

describe('which devices draw the stacked glyph', () => {
  it('a stack or chassis pair discovery reported', () => {
    expect(drawsStacked({ stackKind: 'StackWise' })).toBe(true);
    expect(drawsStacked({ stackMembers: '1 active FOC0000TEST' })).toBe(true);
  });

  it('a device someone marked HA, whatever it is', () => {
    expect(drawsStacked({ ha: true })).toBe(true);
  });

  it('not a single device, nor one whose stack fields were cleared', () => {
    expect(drawsStacked({})).toBe(false);
    expect(drawsStacked({ ha: false })).toBe(false);
    expect(drawsStacked({ stackKind: '  ', stackMembers: '' })).toBe(false);
  });

  it('not one half of a chassis pair drawn as two switches, unless marked HA', () => {
    expect(drawsStacked({ stackKind: 'VSS', stackMembers: '1\n2', stackSplit: true })).toBe(false);
    expect(drawsStacked({ stackKind: 'VSS', stackSplit: true, ha: true })).toBe(true);
  });
});

describe('the stacked glyph as markup', () => {
  it('draws the glyph twice, the one behind cut away where the one in front is', () => {
    const single = glyphMarkup('access-switch', '#123456');
    const stacked = glyphMarkup('access-switch', '#123456', true);
    expect(single).not.toContain('data-stacked');
    expect(stacked).toContain('data-stacked');
    // The chassis body: behind, and in front.
    expect(stacked.match(/<rect x="2" y="8"/g)).toHaveLength(2);
    expect(stacked).toContain('clip-path="url(#cv-stacked-access-switch)"');
    // One path and nothing else: WebKit clips by a single path as it draws,
    // and makes a picture of anything more, kept at the zoom it was made at.
    expect(stacked).toMatch(/<clipPath id="cv-stacked-access-switch"><path clip-rule="evenodd" d="[^"]*"><\/path><\/clipPath>/);
    expect(stacked).not.toContain('<mask');
    expect(stacked).not.toContain('currentColor');
    expect(stacked).toContain('#123456');
  });
});
