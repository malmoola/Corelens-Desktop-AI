import { describe, expect, it } from 'vitest';
import { sameDeviceProps, sameLinkProps } from './flowMemo';

describe('a device on the canvas', () => {
  const data = { label: 'sw-1' };
  const base = { id: 'n1', type: 'device', data, selected: false, width: 76, height: 76, zIndex: 3, draggable: true, positionAbsoluteX: 10, positionAbsoluteY: 20, dragging: false };

  it('does not draw again for being moved or held', () => {
    expect(sameDeviceProps(base, { ...base, positionAbsoluteX: 15, positionAbsoluteY: 26, dragging: true })).toBe(true);
  });

  it('draws again for anything it shows', () => {
    expect(sameDeviceProps(base, { ...base, selected: true })).toBe(false);
    expect(sameDeviceProps(base, { ...base, data: { label: 'sw-1' } })).toBe(false);
    expect(sameDeviceProps(base, { ...base, width: 90 })).toBe(false);
    expect(sameDeviceProps(base, { ...base, zIndex: 4 })).toBe(false);
  });

  it('and for a prop that came or went', () => {
    expect(sameDeviceProps(base, { ...base, parentId: 'z' })).toBe(false);
    const less: Record<string, unknown> = { ...base };
    delete less.draggable;
    expect(sameDeviceProps(base, less)).toBe(false);
  });
});

describe('a link on the canvas', () => {
  const data = { pathType: 'bezier' };
  const base = { id: 'e1', source: 'a', target: 'b', data, selected: false, sourceX: 0, sourceY: 0, targetX: 100, targetY: 80, sourcePosition: 'bottom', targetPosition: 'top' };
  const moved = { ...base, sourceX: 5, sourceY: 9, targetPosition: 'left' };
  const laidOut = (id: string) => id === 'e1';

  it('laid out by the page, does not draw again for the points its handles were measured at', () => {
    expect(sameLinkProps(base, moved, laidOut)).toBe(true);
  });

  it('not laid out, it draws from those points and follows them', () => {
    expect(sameLinkProps(base, moved, () => false)).toBe(false);
    expect(sameLinkProps({ ...base, id: 'e2' }, { ...moved, id: 'e2' }, laidOut)).toBe(false);
  });

  it('draws again for anything else either way', () => {
    expect(sameLinkProps(base, { ...moved, selected: true }, laidOut)).toBe(false);
    expect(sameLinkProps(base, { ...moved, data: { pathType: 'bezier' } }, laidOut)).toBe(false);
    expect(sameLinkProps(base, { ...base, markerEnd: 'url(#x)' }, laidOut)).toBe(false);
  });
});
