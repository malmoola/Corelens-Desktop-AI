import { describe, expect, it } from 'vitest';

import { describeSelection, planPasteStyle, planResize, planText, sampleStyle, shared, SIZE_STEP, withTag, withoutTag } from './bulkEdit';
import type { TopoNode } from '../state/store';

const device = (id: string, over: Record<string, unknown> = {}): TopoNode =>
  ({
    id,
    type: 'device',
    position: { x: 0, y: 0 },
    data: {
      label: id,
      deviceType: 'access-switch',
      tags: [],
      addresses: [],
      locked: false,
      maintenance: false,
      showDetails: true,
      ...over,
    },
  }) as TopoNode;

const note = (id: string): TopoNode =>
  ({
    id,
    type: 'note',
    position: { x: 0, y: 0 },
    data: { title: id, body: '', variant: 'plain', fontSize: 12, locked: false },
  }) as TopoNode;

describe('shared text fields', () => {
  it('agree, disagree, or count a blank as a value of its own', () => {
    const s = describeSelection([device('a', { role: 'Access', site: 'HQ' }), device('b', { role: 'Access' })]);
    expect(s.role).toEqual({ kind: 'same', value: 'Access' });
    expect(s.site).toEqual({ kind: 'mixed' });
    expect(s.rack).toEqual({ kind: 'same', value: '' });
  });
});

describe('shared', () => {
  it('reports a value the whole selection agrees on', () => {
    expect(shared(['a', 'a', 'a'])).toEqual({ kind: 'same', value: 'a' });
  });

  it('reports disagreement rather than picking one', () => {
    expect(shared(['a', 'b'])).toEqual({ kind: 'mixed' });
  });

  it('reports nothing for an empty selection', () => {
    expect(shared([])).toEqual({ kind: 'none' });
  });
});

describe('describeSelection', () => {
  it('separates devices from notes', () => {
    const s = describeSelection([device('a'), note('n1'), device('b')]);
    expect(s.devices).toHaveLength(2);
    expect(s.notes).toHaveLength(1);
  });

  it('reports a device type the selection agrees on', () => {
    const s = describeSelection([device('a'), device('b')]);
    expect(s.deviceType).toEqual({ kind: 'same', value: 'access-switch' });
  });

  it('reports a mixed device type rather than the first one', () => {
    // Showing "access switch" for a selection containing a firewall would
    // make pressing Apply silently turn the firewall into a switch.
    const s = describeSelection([device('a'), device('b', { deviceType: 'firewall' })]);
    expect(s.deviceType).toEqual({ kind: 'mixed' });
  });

  it('separates tags everything carries from tags only some carry', () => {
    const s = describeSelection([
      device('a', { tags: ['site-hq', 'discovered'] }),
      device('b', { tags: ['site-hq'] }),
    ]);
    expect(s.commonTags).toEqual(['site-hq']);
    expect(s.someTags).toEqual(['discovered']);
  });

  it('does not treat a note as a device with no tags', () => {
    // A note in the selection would otherwise drag every common tag out of
    // the list, because it carries none.
    const s = describeSelection([device('a', { tags: ['site-hq'] }), note('n1')]);
    expect(s.commonTags).toEqual(['site-hq']);
  });

  it('reads locked and maintenance across the selection', () => {
    const s = describeSelection([device('a', { locked: true }), device('b', { locked: true })]);
    expect(s.locked).toEqual({ kind: 'same', value: true });
    const mixed = describeSelection([device('a', { locked: true }), device('b')]);
    expect(mixed.locked).toEqual({ kind: 'mixed' });
  });

  it('reads a colour override the same way — same, mixed, or none set at all', () => {
    const none = describeSelection([device('a'), device('b')]);
    expect(none.iconColor).toEqual({ kind: 'same', value: undefined });

    const same = describeSelection([
      device('a', { style: { iconColor: '#ff0000' } }),
      device('b', { style: { iconColor: '#ff0000' } }),
    ]);
    expect(same.iconColor).toEqual({ kind: 'same', value: '#ff0000' });

    const mixed = describeSelection([
      device('a', { style: { background: '#ff0000' } }),
      device('b'),
    ]);
    expect(mixed.background).toEqual({ kind: 'mixed' });
  });

  it('says nothing about a selection with no devices in it', () => {
    const s = describeSelection([note('n1'), note('n2')]);
    expect(s.deviceType).toEqual({ kind: 'none' });
    expect(s.commonTags).toEqual([]);
  });
});

describe('views in a selection', () => {
  it('reports the views everything shares', () => {
    const s = describeSelection([
      device('a', { layers: ['physical', 'logical'] }),
      device('b', { layers: ['physical'] }),
    ]);
    expect(s.commonLayers).toEqual(['physical']);
    expect(s.someLayers).toEqual(['logical']);
  });

  it('counts an unassigned object as not on the view', () => {
    // An unassigned object is drawn on every view but is not on one, and the
    // bulk control has to mean the literal thing: "all of them are on this"
    // is what decides whether a click adds or removes. Excusing the
    // unassigned ones made a mixed selection report "all", so the click took
    // the view off the one object that had it and put it on nothing.
    const s = describeSelection([device('a', { layers: ['physical'] }), device('b')]);
    expect(s.commonLayers).toEqual([]);
    expect(s.someLayers).toEqual(['physical']);
  });

  it('says nothing when nothing has been assigned', () => {
    const s = describeSelection([device('a'), device('b')]);
    expect(s.commonLayers).toEqual([]);
    expect(s.someLayers).toEqual([]);
  });
});

describe('tags', () => {
  it('adds a tag', () => {
    expect(withTag(['a'], 'b')).toEqual(['a', 'b']);
  });

  it('does not add a tag twice', () => {
    expect(withTag(['a'], 'a')).toEqual(['a']);
  });

  it('ignores blank input rather than adding an empty tag', () => {
    expect(withTag(['a'], '   ')).toEqual(['a']);
  });

  it('trims what it is given', () => {
    expect(withTag([], '  site-hq ')).toEqual(['site-hq']);
  });

  it('removes a tag and leaves the rest in order', () => {
    expect(withoutTag(['a', 'b', 'c'], 'b')).toEqual(['a', 'c']);
  });

  it('removing a tag nothing carries changes nothing', () => {
    expect(withoutTag(['a'], 'z')).toEqual(['a']);
  });
});

// ---------------------------------------------------------------------------
// Size, text and style for a whole selection.

const sized = (n: TopoNode, width: number, height: number, x = 0, y = 0): TopoNode => ({ ...n, position: { x, y }, width, height }) as TopoNode;
const card = (id: string, over: Record<string, unknown> = {}) => sized(device(id, over), 176, 96);

describe('resizing a selection', () => {
  it('sets a width on every shape and keeps each centred where it was', () => {
    const a = sized(device('a', { deviceType: 'rectangle' }), 100, 60, 0, 0);
    const b = sized(device('b', { deviceType: 'rectangle' }), 200, 80, 500, 300);
    const { changed, skipped } = planResize([a, b], { kind: 'set', width: 160 }, 'card');
    expect(skipped).toBe(0);
    const [na, nb] = changed;
    expect([na!.width, na!.height]).toEqual([160, 60]);
    expect(na!.position.x + 160 / 2).toBe(0 + 100 / 2);
    expect(na!.position.y).toBe(0);
    expect([nb!.width, nb!.height]).toEqual([160, 80]);
    expect(nb!.position.x + 160 / 2).toBe(500 + 200 / 2);
  });

  it('keeps a symbol square, as its corner handle does', () => {
    const glyph = sized(device('g'), 76, 76);
    const { changed } = planResize([glyph], { kind: 'set', height: 120 }, 'glyph');
    expect([changed[0]!.width, changed[0]!.height]).toEqual([120, 120]);
  });

  it('steps larger and smaller by the same factor, and not below a shape’s floor', () => {
    const a = card('a');
    const up = planResize([a], { kind: 'step', direction: 1 }, 'card').changed[0]!;
    expect([up.width, up.height]).toEqual([Math.round(176 * SIZE_STEP), Math.round(96 * SIZE_STEP)]);
    const tiny = sized(device('t', { deviceType: 'rectangle' }), 82, 58);
    const down = planResize([tiny], { kind: 'step', direction: -1 }, 'card').changed[0]!;
    expect([down.width, down.height]).toEqual([80, 56]);
  });

  it('makes every shape the size of another', () => {
    const { changed } = planResize([card('a'), card('b'), sized(note('n'), 260, 160)], { kind: 'match', to: { width: 300, height: 60 } }, 'card');
    // A note is never shorter than its corner handle lets it be.
    expect(changed.map((n) => [n.width, n.height])).toEqual([[300, 60], [300, 60], [300, 80]]);
  });

  it('makes a symbol the square that fits in a wider shape’s size, not one as wide as it', () => {
    const glyph = sized(device('g', { deviceType: 'router' }), 76, 76);
    const matched = planResize([glyph], { kind: 'match', to: { width: 300, height: 80 } }, 'glyph').changed[0]!;
    expect([matched.width, matched.height]).toEqual([80, 80]);
    const fromNote = sampleStyle(sized(note('n'), 300, 80))!;
    const pasted = planPasteStyle([glyph], fromNote, true, 'glyph').changed[0]!;
    expect([pasted.width, pasted.height]).toEqual([80, 80]);
  });

  it('leaves a locked shape alone and counts it', () => {
    const { changed, skipped } = planResize([card('a'), card('b', { locked: true })], { kind: 'set', width: 300 }, 'card');
    expect(changed.map((n) => n.id)).toEqual(['a']);
    expect(skipped).toBe(1);
  });

  it('returns nothing for a shape already that size', () => {
    expect(planResize([card('a')], { kind: 'set', width: 176, height: 96 }, 'card').changed).toEqual([]);
  });

  it('with the grid on, keeps each shape’s top left corner on the grid, so a row keeps its top edge', () => {
    const glyph = sized(device('g'), 76, 76, 120, 120);
    const up = planResize([glyph], { kind: 'step', direction: 1 }, 'glyph', 12).changed[0]!;
    expect([up.width, up.height]).toEqual([95, 95]);
    expect(up.position).toEqual({ x: 120, y: 120 });
    const small = sized(device('s'), 72, 72, 120, 120);
    expect(planResize([small], { kind: 'set', width: 90 }, 'glyph', 12).changed[0]!.position).toEqual({ x: 120, y: 120 });
    // A row along y = 120, of different heights, made one size.
    const row = [sized(device('a', { deviceType: 'rectangle' }), 100, 60, 0, 120), sized(device('b', { deviceType: 'rectangle' }), 100, 96, 144, 120)];
    const same = planResize(row, { kind: 'match', to: { width: 100, height: 96 } }, 'card', 12).changed;
    expect(same.map((n) => n.position.y)).toEqual([120]);
    // A shape that was off the grid is put on it.
    const off = sized(device('o', { deviceType: 'rectangle' }), 100, 60, 113, 118);
    expect(planResize([off], { kind: 'set', width: 120 }, 'card', 12).changed[0]!.position).toEqual({ x: 108, y: 120 });
    // Pasting a size does the same.
    const sample = { kind: 'device' as const, size: { width: 240, height: 120 } };
    expect(planPasteStyle([sized(device('p', { deviceType: 'rectangle' }), 100, 60, 120, 120)], sample, true, 'card', 12).changed[0]!.position).toEqual({ x: 120, y: 120 });
  });

  it('says what size the selection shares, or that it is mixed', () => {
    expect(describeSelection([card('a'), card('b')]).width).toEqual({ kind: 'same', value: 176 });
    const s = describeSelection([card('a'), sized(device('b'), 100, 96)]);
    expect(s.width).toEqual({ kind: 'mixed' });
    expect(s.height).toEqual({ kind: 'same', value: 96 });
    expect(describeSelection([card('a', { locked: true }), card('b')]).lockedCount).toBe(1);
  });
});

describe('text across a selection', () => {
  it('sets a face, a size and a colour on a device’s name and a note’s text alike', () => {
    const out = planText([card('a'), sized(note('n'), 260, 160)], { font: 'serif', size: 18, color: '#112233' });
    const [a, n] = out;
    expect((a!.data as { labelStyle?: unknown }).labelStyle).toEqual({ font: 'serif', size: 18, color: '#112233' });
    expect(n!.data).toMatchObject({ font: 'serif', fontSize: 18, textColor: '#112233' });
  });

  it('gives bold, italic, alignment and a background to names only', () => {
    const out = planText([card('a'), note('n')], { bold: true, italic: true, align: 'left', background: '#ffeeaa' });
    expect(out.map((n) => n.id)).toEqual(['a']);
    expect((out[0]!.data as { labelStyle?: unknown }).labelStyle).toEqual({ bold: true, italic: true, align: 'left', background: '#ffeeaa' });
  });

  it('puts a field back to its default, and drops a style left empty', () => {
    const styled = card('a', { labelStyle: { font: 'mono', size: 20 } });
    const once = planText([styled], { font: null })[0]!;
    expect((once.data as { labelStyle?: unknown }).labelStyle).toEqual({ size: 20 });
    const twice = planText([once], { size: null })[0]!;
    expect('labelStyle' in twice.data).toBe(false);
  });

  it('holds sizes to each kind’s range and refuses what is not a colour or a face', () => {
    const [a, n] = planText([card('a'), note('n')], { size: 99 });
    expect((a!.data as { labelStyle: { size: number } }).labelStyle.size).toBe(48);
    expect((n!.data as { fontSize: number }).fontSize).toBe(40);
    expect(planText([card('a')], { color: 'red; background:url(x)' })).toEqual([]);
    expect(planText([card('a')], { font: 'comic' as never })).toEqual([]);
  });

  it('changes nothing it does not change, so nothing else is drawn again', () => {
    const a = card('a', { labelStyle: { bold: true } });
    expect(planText([a], { bold: true })).toEqual([]);
  });

  it('reads the selection’s text as shared or mixed', () => {
    const s = describeSelection([card('a', { labelStyle: { font: 'serif', size: 13 } }), sized(note('n'), 260, 160)]);
    expect(s.font).toEqual({ kind: 'mixed' });
    expect(s.textSize).toEqual({ kind: 'mixed' });
    const t = describeSelection([card('a', { labelStyle: { font: 'serif', bold: true } }), card('b', { labelStyle: { font: 'serif' } })]);
    expect(t.font).toEqual({ kind: 'same', value: 'serif' });
    expect(t.bold).toEqual({ kind: 'mixed' });
    expect(t.align).toEqual({ kind: 'same', value: 'center' });
  });
});

describe('copy style, paste style', () => {
  const source = sized(device('src', { style: { background: '#000000', border: '#ff0000' }, labelStyle: { font: 'mono', size: 16, bold: true } }), 240, 120);

  it('puts a device’s colours and name style on every device, and takes off what the source does not have', () => {
    const sample = sampleStyle(source)!;
    const target = card('b', { style: { iconColor: '#00ff00' }, labelStyle: { italic: true } });
    const { changed, skipped } = planPasteStyle([target], sample, false, 'card');
    expect(skipped).toBe(0);
    expect(changed[0]!.data).toMatchObject({ style: { background: '#000000', border: '#ff0000' }, labelStyle: { font: 'mono', size: 16, bold: true } });
    expect((changed[0]!.data as { style: Record<string, unknown> }).style.iconColor).toBeUndefined();
    expect([changed[0]!.width, changed[0]!.height]).toEqual([176, 96]);
  });

  it('takes the size too when asked, about each centre, but not on a locked shape', () => {
    const sample = sampleStyle(source)!;
    const { changed, skipped } = planPasteStyle([card('b'), card('c', { locked: true })], sample, true, 'card');
    expect(skipped).toBe(1);
    const b = changed.find((n) => n.id === 'b')!;
    expect([b.width, b.height]).toEqual([240, 120]);
    expect(b.position.x + 120).toBe(88);
    // The locked one still takes the look, only not the size.
    const c = changed.find((n) => n.id === 'c')!;
    expect([c.width, c.height]).toEqual([176, 96]);
    expect((c.data as { labelStyle?: unknown }).labelStyle).toEqual({ font: 'mono', size: 16, bold: true });
  });

  it('gives a note only what a device’s name shares with it, and a device only what a note’s text does', () => {
    const toNote = planPasteStyle([sized(note('n'), 260, 160)], sampleStyle(source)!, false, 'card').changed[0]!;
    expect(toNote.data).toMatchObject({ font: 'mono', fontSize: 16, variant: 'plain' });
    expect((toNote.data as { background?: string }).background).toBeUndefined();
    const fromNote = sampleStyle({ ...note('m'), data: { ...note('m').data, font: 'serif', fontSize: 20, textColor: '#123456', background: '#ffffff' } } as TopoNode)!;
    const toDevice = planPasteStyle([card('d', { style: { background: '#abcdef' } })], fromNote, false, 'card').changed[0]!;
    expect(toDevice.data).toMatchObject({ style: { background: '#abcdef' }, labelStyle: { font: 'serif', size: 20, color: '#123456' } });
  });

  it('maps the default text size of one kind to the default of the other, both ways', () => {
    const plainNote = sampleStyle({ ...note('m'), data: { ...note('m').data, fontSize: 13 } } as TopoNode)!;
    const { changed } = planPasteStyle([card('d')], plainNote, false, 'card');
    expect(changed, 'a plain note has no text style to give a plain device').toEqual([]);
    const sizedNote = { ...note('k'), data: { ...note('k').data, fontSize: 20 } } as TopoNode;
    const plainDevice = sampleStyle(card('p'))!;
    const back = planPasteStyle([sizedNote], plainDevice, false, 'card').changed[0]!;
    expect((back.data as { fontSize: number }).fontSize, 'a device with no size gives a note its default').toBe(13);
  });

  it('is a copy: changing what was pasted does not change the source', () => {
    const sample = sampleStyle(source)!;
    const pasted = planPasteStyle([card('b')], sample, false, 'card').changed[0]!;
    (pasted.data as { labelStyle: { size: number } }).labelStyle.size = 40;
    expect((source.data as { labelStyle: { size: number } }).labelStyle.size).toBe(16);
  });
});
