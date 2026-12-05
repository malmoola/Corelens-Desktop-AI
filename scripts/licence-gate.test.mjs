/**
 * The licence gate the notices generator applies before it writes
 * THIRD-PARTY-NOTICES.md: a component of each kind that may not ship in a
 * build sold under Corelens's own licence stops it, and the ones that may
 * pass, with the option taken recorded where a licence offers a choice.
 */
import { describe, expect, it } from 'vitest';

import { gate, verdict } from './licence-gate.mjs';

const MIT_TEXT = 'Permission is hereby granted, free of charge, to any person obtaining a copy of this software';

describe('the licence gate', () => {
  it.each([
    ['a bare GPL', 'GPL'],
    ['GPLv3 as Python packages write it', 'GPLv3'],
    ['the GPL by its full name', 'GNU General Public License v3 (GPLv3)'],
    ['GPL-2.0-or-later', 'GPL-2.0-or-later'],
    ['the AGPL', 'AGPL-3.0-only'],
    ['the AGPL by its full name', 'GNU Affero General Public License v3'],
    ['the SSPL', 'SSPL-1.0'],
    ['the EUPL', 'EUPL-1.2'],
    ['a choice between copyleft licences only', 'GPL-2.0 OR GPL-3.0'],
    ['a copyleft licence joined to a permissive one', 'MIT AND GPL-3.0-only'],
    ['the GPL joined to the EPL', 'EPL-2.0 AND GPL-3.0-or-later'],
    ['CC-BY-NC', 'CC-BY-NC-4.0'],
    ['CC-BY-SA', 'CC-BY-SA-4.0'],
    ['the Business Source License', 'BUSL-1.1'],
    ['the Commons Clause on a permissive licence', 'Apache-2.0 WITH Commons-Clause'],
    ['non-commercial terms in words', 'Free for non-commercial use'],
    ['the Elastic License', 'Elastic-2.0'],
    ['the GCC exception on a GPL it was not written for', 'GPL-2.0-or-later WITH GCC-exception-3.1'],
    ['another exception on the GPL', 'GPL-3.0-or-later WITH Classpath-exception-2.0'],
    ['the GCC exception beside a plain GPL', 'GPL-3.0-or-later WITH GCC-exception-3.1 AND GPL-2.0-only'],
  ])('stops a component under %s', (_, licence) => {
    const v = verdict(licence, [MIT_TEXT]);
    expect(v.ok, licence).toBe(false);
    const { failures } = gate([{ name: 'fake', version: '1.0.0', licence, texts: [MIT_TEXT] }]);
    expect(failures).toEqual([expect.objectContaining({ name: 'fake', version: '1.0.0' })]);
  });

  it('stops a component with no licence declared and no licence file', () => {
    expect(verdict('', [])).toEqual({ ok: false, why: expect.stringMatching(/no licence/) });
    expect(gate([{ name: 'fake', version: '1.0.0', licence: '', texts: [] }]).failures).toHaveLength(1);
  });

  it('stops a component whose licence text carries restrictive terms whatever its manifest says', () => {
    expect(verdict('MIT', ['"Commons Clause" License Condition v1.0. The Software is provided to you by the Licensor under the License'])).toMatchObject({ ok: false });
    expect(verdict('', ['Business Source License 1.1'])).toMatchObject({ ok: false });
  });

  it.each([
    ['MIT', undefined],
    ['MIT OR Apache-2.0', undefined],
    ['(MIT OR Apache-2.0) AND Unicode-3.0', undefined],
    ['MIT/Apache-2.0', undefined],
    ['LGPL-2.1-or-later', undefined],
    ['MPL-2.0', undefined],
    ['EPL-2.0', undefined],
    ['the Eclipse Public License 2.0', undefined],
    // A choice of the EPL or the GPL, as elkjs offers: the EPL is taken.
    ['EPL-2.0 OR GPL-3.0-or-later', 'EPL-2.0'],
    ['MIT OR EPL-2.0', 'MIT'],
    ['MIT OR GPL-3.0-only', 'MIT'],
    ['MIT OR Apache-2.0 OR LGPL-2.1-or-later', 'MIT'],
    ['Apache-2.0 OR GPL-2.0-only', 'Apache-2.0'],
    // GCC's runtime libraries, which every program GCC compiles may ship
    // under its own terms.
    ['GPL-3.0-or-later WITH GCC-exception-3.1', undefined],
    ['GPL-3.0-only WITH GCC-exception-3.1', undefined],
  ])('lets %s through, recording the option taken where there is a choice', (licence, taken) => {
    expect(verdict(licence, [MIT_TEXT])).toEqual(taken ? { ok: true, taken } : { ok: true });
  });

  it('lets a component with no declared licence through when its licence file is found', () => {
    expect(verdict('', [MIT_TEXT])).toEqual({ ok: true });
  });

  it('does not take the LGPL for the GPL', () => {
    expect(verdict('GNU Lesser General Public License v2 or later (LGPLv2+)', [MIT_TEXT])).toEqual({ ok: true });
  });

  it('reports every failure and every choice at once', () => {
    const { failures, choices } = gate([
      { name: 'a', version: '1', licence: 'GPL-3.0-only', texts: [MIT_TEXT] },
      { name: 'b', version: '1', licence: 'MIT OR GPL-3.0-only', texts: [MIT_TEXT] },
      { name: 'c', version: '1', licence: 'BUSL-1.1', texts: [MIT_TEXT] },
      { name: 'd', version: '1', licence: 'MIT', texts: [MIT_TEXT] },
    ]);
    expect(failures.map((f) => f.name)).toEqual(['a', 'c']);
    expect(choices).toEqual([{ name: 'b', version: '1', licence: 'MIT OR GPL-3.0-only', taken: 'MIT' }]);
  });
});

describe('the Eclipse Public License', () => {
  // The notices describe what the EPL-2.0 asks; an earlier version asks
  // other things, so it is not let through as if it were the same licence.
  it.each([['EPL-1.0'], ['EPL-1.0 OR GPL-2.0'], ['Eclipse Public License 1.0'], ['Eclipse Public License - v 1.0']])('stops %s', (licence) => {
    expect(verdict(licence, [MIT_TEXT])).toEqual({ ok: false, why: expect.stringMatching(/Eclipse Public License other than 2\.0/) });
  });

  it.each([['EPL-2.0'], ['Eclipse Public License 2.0'], ['Eclipse Public License - v 2.0'], ['Eclipse Public License v2.0']])('lets %s through', (licence) => {
    expect(verdict(licence, [MIT_TEXT])).toEqual({ ok: true });
  });

  it('still takes a permissive licence over it', () => {
    expect(verdict('MIT OR EPL-1.0', [MIT_TEXT])).toEqual({ ok: true, taken: 'MIT' });
  });
});
