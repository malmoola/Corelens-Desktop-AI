import { describe, expect, it } from 'vitest';
import { diagramTargets, matchesTarget, selectionLacksAddress, selectionTargets } from './backupTargets';

const at = (address: string, over = {}) => ({ label: 'EXAMPLE-SW', addresses: [{ address, isPrimary: true }], ...over });

describe('what a backup is taken of', () => {
  it('lists a device drawn on two pages once', () => {
    // Both pages' nodes, as the panel hands them over.
    const targets = diagramTargets([at('192.0.2.10'), at('192.0.2.11', { label: 'OTHER' }), at('192.0.2.10')], [], '');
    expect(targets.map((t) => t.address)).toEqual(['192.0.2.10', '192.0.2.11']);
  });

  it('treats the same address with stray spaces as the same device', () => {
    expect(diagramTargets([at('192.0.2.10'), at(' 192.0.2.10 ')], [], '')).toHaveLength(1);
  });

  it('keeps what each drawing adds: commands, tags, a role', () => {
    const t = diagramTargets(
      [at('192.0.2.10', { showCommands: 'show clock', tags: ['core'] }), at('192.0.2.10', { showCommands: 'show clock\nshow users', tags: ['edge'], role: 'core' })],
      [],
      'HQ',
    )[0]!;
    expect(t.commands).toEqual(['show clock', 'show users']);
    expect(t.own).toBe(2);
    expect(t.tags).toEqual(['core', 'edge']);
    expect(t.role).toBe('core');
    expect(t.site).toBe('HQ');
  });

  it('leaves out a device with no address', () => {
    expect(diagramTargets([{ label: 'x', addresses: [] }], [], '')).toEqual([]);
  });
});

describe('a selection on the diagram, handed to Backups', () => {
  it('takes each device with an address once, and nothing else', () => {
    const dev = (label: string, address?: string) => ({
      type: 'device',
      data: { label, addresses: address === undefined ? [] : [{ address: 'x', isPrimary: false }, { address, isPrimary: true }] },
    });
    const got = selectionTargets([
      dev('EXAMPLE-SW-1', ' 192.0.2.10 '),
      { type: 'note', data: { title: 'a note' } },
      dev('EXAMPLE-SW-2'),
      dev('EXAMPLE-SW-1 again', '192.0.2.10'),
      dev('EXAMPLE-RTR-1', '192.0.2.20'),
    ]);
    expect(got).toEqual([
      { address: '192.0.2.10', name: 'EXAMPLE-SW-1' },
      { address: '192.0.2.20', name: 'EXAMPLE-RTR-1' },
    ]);
  });
});

describe('whether a selection handed to Backups leaves a device out', () => {
  const dev = (label: string, address?: string, deviceType = 'access-switch') => ({
    type: 'device',
    data: { label, deviceType, addresses: address === undefined ? [] : [{ address, isPrimary: true }] },
  });

  it('does where a device of it has no address', () => {
    expect(selectionLacksAddress([dev('EXAMPLE-SW-1', '192.0.2.10'), dev('EXAMPLE-SW-2')])).toBe(true);
    expect(selectionLacksAddress([dev('EXAMPLE-SW-1', '192.0.2.10'), dev('EXAMPLE-SW-2', '  ')])).toBe(true);
  });

  it('does not where every device has one, though two drawings share it', () => {
    // One device drawn twice is one backup: fewer targets than drawings,
    // and none of them without an address.
    const twice = [dev('EXAMPLE-SW-1', '192.0.2.10'), dev('EXAMPLE-SW-1 again', '192.0.2.10'), dev('EXAMPLE-RTR-1', '192.0.2.20')];
    expect(selectionTargets(twice)).toHaveLength(2);
    expect(selectionLacksAddress(twice)).toBe(false);
  });

  it('does not for what is no device: a note, a zone, a box, a line of text', () => {
    expect(selectionLacksAddress([
      dev('EXAMPLE-SW-1', '192.0.2.10'),
      { type: 'note', data: { title: 'a note' } },
      dev('Server room', undefined, 'zone'),
      dev('A box', undefined, 'rectangle'),
      dev('A caption', undefined, 'text'),
    ])).toBe(false);
  });
});

describe('the list filtered as it is typed', () => {
  const t = (name: string, address: string, over: { role?: string; tags?: string[]; site?: string } = {}) => ({
    name, address, role: undefined as string | undefined, tags: [] as string[], site: '', ...over,
  });
  const list = [
    t('EXAMPLE-SW-1', '192.0.2.10', { tags: ['bench'], site: 'North' }),
    t('EXAMPLE-RTR-1', '192.0.2.20', { role: 'Edge Router' }),
    t('EXAMPLE-FW-1', '198.51.100.1', { role: 'Firewall' }),
  ];
  const shown = (q: string) => list.filter((x) => matchesTarget(x, q)).map((x) => x.name);

  it('shows everything for an empty filter', () => {
    expect(shown('   ')).toHaveLength(3);
  });

  it('matches a name, an address, a role, a tag or a site, whatever the case', () => {
    expect(shown('rtr')).toEqual(['EXAMPLE-RTR-1']);
    expect(shown('198.51')).toEqual(['EXAMPLE-FW-1']);
    expect(shown('ROUTER')).toEqual(['EXAMPLE-RTR-1']);
    expect(shown('Bench')).toEqual(['EXAMPLE-SW-1']);
    expect(shown('north')).toEqual(['EXAMPLE-SW-1']);
  });

  it('needs every word typed to match, each anywhere', () => {
    expect(shown('192.0.2 bench')).toEqual(['EXAMPLE-SW-1']);
    expect(shown('192.0.2 firewall')).toEqual([]);
  });
});
