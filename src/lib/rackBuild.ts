/**
 * What building racks from the devices came to, and the line that says it.
 *
 * A height taken for granted is said with the devices it was given to, and a
 * device that is not placed is named with what is missing and where to set
 * it: "every device that names a rack is already in it" stood beside an empty
 * room of racks while three devices named one and said no height.
 */
import { t } from '../i18n';

export interface BuiltRacks {
  /** Racks made, and devices given their place. */
  racks: number;
  placed: number;
  /** Devices their rack has no room for. */
  full: string[];
  /** Devices that said no height and were taken as 1U. */
  assumed: string[];
  /** Stacks drawn as one device, given one U for each member. */
  stacked: { label: string; units: number }[];
  /** Devices that name a rack and no height, where none can be taken for
   *  granted: an access point, whose Rack / room is a room. */
  unsaid: string[];
  /** Devices with a U and no height, where it would not fit at that U. */
  blocked: { label: string; problem: string }[];
  /** How many devices name a rack at all. */
  named: number;
}

/** The most names a line lists before it counts the rest. */
const NAMES = 6;
const listed = (names: readonly string[]): string =>
  names.slice(0, NAMES).join(', ') + (names.length > NAMES ? t('rackPanel.built.more', { count: names.length - NAMES }) : '');

export function builtRacksSaid(r: BuiltRacks): string {
  const parts: string[] = [];
  if (r.racks > 0 || r.placed > 0) parts.push(t('rackPanel.built.added', { racks: t('plural.rack', { count: r.racks }), devices: t('plural.device', { count: r.placed }) }));
  if (r.assumed.length > 0) parts.push(t('rackPanel.built.assumed', { count: r.assumed.length, list: listed(r.assumed) }));
  if (r.stacked.length > 0) parts.push(t('rackPanel.built.stacked', { list: listed(r.stacked.map((s) => `${s.label} (${s.units}U)`)) }));
  if (r.unsaid.length > 0) parts.push(t('rackPanel.built.unsaid', { count: r.unsaid.length, list: listed(r.unsaid) }));
  if (r.blocked.length > 0) parts.push(t('rackPanel.built.blocked', { list: listed(r.blocked.map((b) => `${b.label} (${b.problem})`)) }));
  if (r.full.length > 0) parts.push(t('rackPanel.built.full', { list: listed(r.full) }));
  if (parts.length === 0) parts.push(t(r.named === 0 ? 'rackPanel.built.noneNamed' : 'rackPanel.built.nothing'));
  return parts.join(' ');
}
