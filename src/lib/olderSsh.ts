/**
 * What a collector run is told about the older SSH algorithms: SHA-1 key
 * exchange, CBC ciphers and SHA-1 MACs, which some older switches agree on
 * and nothing newer.
 *
 * The collector's session offers a device the newer algorithms first. A device
 * that agrees on none of them is connected to once more with the older
 * ones offered after the newer, and its log says so, unless the run
 * forbids that second connection. A device named by its address is offered
 * the older ones on its first connection either way. The classic crawler
 * takes neither choice: it offers the older ones after the newer on every
 * connection.
 */
import type { CollectionInput } from './ipc';

/** The form's two controls: the addresses named, and the tick that leaves
 *  every other device to the newer algorithms alone. */
export type OlderSshChoice = { addresses: string; forbidOthers: boolean };

type OlderSshInput = Pick<CollectionInput, 'legacySshHosts' | 'forbidOlderSsh'>;

/**
 * The two fields a run is sent. With `earlier`, what a run collected again
 * was sent the first time: its addresses stay named, and what it forbade
 * stays forbidden, whatever the form holds now.
 */
export function olderSshForRun(choice: OlderSshChoice, earlier?: OlderSshInput): Required<OlderSshInput> {
  const typed = choice.addresses.split(/[\s,;]+/).map((a) => a.trim()).filter(Boolean);
  return {
    legacySshHosts: [...new Set([...(earlier?.legacySshHosts ?? []), ...typed])],
    forbidOlderSsh: choice.forbidOthers || !!earlier?.forbidOlderSsh,
  };
}

/** The tick as a setting: kept only when ticked, like the form's others. */
export const forbidOlderSshToSetting = (forbid: boolean): string | null => (forbid ? 'true' : null);

/** The tick as it was kept; off where nothing was. */
export const forbidOlderSshFromSetting = (value: string | null | undefined): boolean => value === 'true';
