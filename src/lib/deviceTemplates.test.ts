import { describe, expect, it } from 'vitest';

import { GENERIC_TEMPLATES, deviceFieldsFrom, matchTemplate, planTemplateFill, templateFromNetboxYaml, type DeviceTemplate } from './deviceTemplates';
import type { DeviceNodeData } from '../types/domain';

describe('the generic templates', () => {
  it('each has a whole height, a depth and a class or a kind, and ids are unique', () => {
    const ids = new Set<string>();
    for (const t of GENERIC_TEMPLATES) {
      expect(Number.isInteger(t.units)).toBe(true);
      expect(['full', 'half']).toContain(t.depth);
      expect(t.deviceType || t.furniture).toBeTruthy();
      expect(ids.has(t.id)).toBe(false);
      ids.add(t.id);
    }
    expect(GENERIC_TEMPLATES.length).toBeGreaterThanOrEqual(24);
  });

  it('applying one sets the rack fields a device has', () => {
    const t = GENERIC_TEMPLATES.find((x) => x.id === 'sw-48-poe-1u')!;
    expect(deviceFieldsFrom(t)).toEqual({ rackUnits: 1, rackDepth: 'half', depthMm: 400, portCount: 48, portNaming: 'Gi1/0/{n}', powerW: 740, weightKg: 7, airflow: 'front-to-back' });
  });
});

// A device type in the shape the NetBox devicetype-library uses, with
// invented names — nothing from the library itself is here.
const YAML = `---
manufacturer: Example Networks
model: EX-48P
slug: example-networks-ex-48p
part_number: EX-48P-R
u_height: 1
is_full_depth: false
airflow: front-to-rear
weight: 12.5
weight_unit: lb
console-ports:
  - name: console
    type: rj-45
power-ports:
  - name: PS1
    type: iec-60320-c14
    maximum_draw: 350
  - name: PS2
    type: iec-60320-c14
    maximum_draw: 350
interfaces:
  - name: GigabitEthernet1/0/1
    type: 1000base-t
  - name: GigabitEthernet1/0/2
    type: 1000base-t
  - name: TenGigabitEthernet1/1/1
    type: 10gbase-x-sfpp
`;

describe('a NetBox device type', () => {
  it('reads the rack\'s fields: height, depth, airflow, weight in kilograms, supplies and their draw, ports and their naming', async () => {
    const r = await templateFromNetboxYaml(YAML, 'nb-1');
    expect('template' in r).toBe(true);
    const t = ('template' in r ? r.template : null)!;
    expect(t).toMatchObject({ id: 'nb-1', name: 'Example Networks EX-48P', source: 'netbox', manufacturer: 'Example Networks', model: 'EX-48P', partNumber: 'EX-48P-R', units: 1, depth: 'half', airflow: 'front-to-back', weightKg: 5.7, psus: 2, powerW: 700, ports: 3, portNaming: 'GigabitEthernet1/0/{n}' });
    expect(t.deviceType).toBe('l3-switch');
  });

  it('rounds a half-U height up, and knows a PDU by its outlets', async () => {
    const pdu = await templateFromNetboxYaml('manufacturer: X\nmodel: Strip 8\nu_height: 0.5\npower-outlets:\n  - name: 1\n  - name: 2\n', 'nb-2');
    expect('template' in pdu && pdu.template).toMatchObject({ units: 1, furniture: 'pdu', outlets: 2 });
  });

  it('says what is wrong with a file that is not a device type', async () => {
    expect(await templateFromNetboxYaml('just: words', 'x')).toEqual({ problem: expect.stringMatching(/no "model"/) });
    expect(await templateFromNetboxYaml('- a\n- b', 'x')).toEqual({ problem: expect.stringMatching(/one YAML document/) });
    expect(await templateFromNetboxYaml('a: [unclosed', 'x')).toEqual({ problem: expect.stringMatching(/not YAML/) });
  });
});

// Templates in the shape an imported NetBox device type takes, with
// invented makers and models.
const nb = (id: string, manufacturer: string, model: string, partNumber: string | undefined, units: number): DeviceTemplate => ({
  id, name: `${manufacturer} ${model}`, source: 'netbox', manufacturer, model, ...(partNumber ? { partNumber } : {}), deviceType: 'access-switch', units, depth: 'full', powerW: 120, airflow: 'front-to-back',
});
const EX48 = nb('nb-ex48', 'Example Networks', 'EX Series 48P', 'EX-48P-R', 1);
const EX96 = nb('nb-ex96', 'Example Networks', 'EX Series 96P', 'EX-96P-R', 2);
const BOX = nb('nb-box', 'Sample Systems', 'Box 4000', undefined, 4);

describe('matching a device\'s model to a template', () => {
  it('finds the template by part number, then by model, whatever the case and punctuation', () => {
    expect(matchTemplate('EX-48P-R', [EX48, EX96])?.id).toBe('nb-ex48');
    expect(matchTemplate('ex 96p r', [EX48, EX96])?.id).toBe('nb-ex96');
    expect(matchTemplate('ex series 48p', [EX48, EX96])?.id).toBe('nb-ex48');
    expect(matchTemplate('Box-4000', [BOX])?.id).toBe('nb-box');
    // A model a neighbour reports with the maker in front of it.
    expect(matchTemplate('example networks EX-96P-R', [EX48, EX96])?.id).toBe('nb-ex96');
  });

  it('matches exactly or not at all', () => {
    expect(matchTemplate('EX-48P', [EX48, EX96])).toBeNull();
    expect(matchTemplate('EX-48P-R2', [EX48, EX96])).toBeNull();
    expect(matchTemplate('EX Series', [EX48, EX96])).toBeNull();
    expect(matchTemplate('', [EX48])).toBeNull();
    expect(matchTemplate(undefined, [EX48])).toBeNull();
    expect(matchTemplate('---', [EX48])).toBeNull();
    // The generic set names no model, so nothing ever matches it.
    expect(matchTemplate('Server, 1U', GENERIC_TEMPLATES)).toBeNull();
  });

  it('matches nothing where two templates answer to the same name', () => {
    const twin = { ...EX48, id: 'nb-ex48-again', units: 2 };
    expect(matchTemplate('EX-48P-R', [EX48, twin])).toBeNull();
    // The same file imported twice is one answer, not two.
    expect(matchTemplate('EX-48P-R', [EX48, { ...EX48 }])?.id).toBe('nb-ex48');
  });

  it('prefers a part number to another template\'s model of the same spelling', () => {
    const confusing = nb('nb-confusing', 'Other Maker', 'EX-48P-R', 'OM-1', 3);
    expect(matchTemplate('EX-48P-R', [confusing, EX48])?.id).toBe('nb-ex48');
  });
});

describe('filling heights from templates', () => {
  const device = (id: string, label: string, over: Partial<DeviceNodeData> = {}) => ({
    id, data: { label, deviceType: 'access-switch', tags: [], addresses: [], ...over } as DeviceNodeData,
  });

  it('gives each device without a height its template\'s rack fields, and lists what matched nothing', () => {
    const plan = planTemplateFill(
      [
        device('a', 'ACC-1', { model: 'EX-48P-R' }),
        device('b', 'ACC-2', { model: 'ex-96p-r', vendor: 'Kept Vendor', powerW: 99 }),
        device('c', 'CORE', { model: 'ZZ-9000' }),
        device('d', 'Laptop'),
        device('e', 'Placed', { model: 'EX-48P-R', rackUnits: 3 }),
        // The same device on a second page is one device.
        device('a', 'ACC-1', { model: 'EX-48P-R' }),
      ],
      [EX48, EX96],
    );
    expect([...plan.patches.keys()]).toEqual(['a', 'b']);
    expect(plan.patches.get('a')).toEqual({ rackUnits: 1, rackDepth: 'full', powerW: 120, airflow: 'front-to-back', vendor: 'Example Networks' });
    // What the device already says is not overwritten, and the model the
    // device reported stays the model.
    expect(plan.patches.get('b')).toEqual({ rackUnits: 2, rackDepth: 'full', airflow: 'front-to-back' });
    expect(plan.matched.map((m) => [m.label, m.template])).toEqual([['ACC-1', 'Example Networks EX Series 48P'], ['ACC-2', 'Example Networks EX Series 96P']]);
    expect(plan.unmatched).toEqual([{ id: 'c', label: 'CORE', model: 'ZZ-9000' }]);
    expect(plan.noModel).toBe(1);
  });
});
