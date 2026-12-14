import type { DeviceNodeData } from '../types/domain';

/**
 * Whether a device draws the stacked glyph.
 *
 * A stack or chassis pair discovery reported, an HA cluster or vPC/MLAG/VSX
 * pair a collection found, or HA ticked by hand. Not one
 * half of a chassis pair drawn as two switches: that half still
 * carries the pair's stack fields, so the inspector lists both members, but
 * it is one box.
 */
export function drawsStacked(d: Pick<DeviceNodeData, 'ha' | 'haPair' | 'stackKind' | 'stackMembers' | 'stackSplit'>): boolean {
  if (d.ha || d.haPair) return true;
  if (d.stackSplit) return false;
  return Boolean(d.stackKind?.trim() || d.stackMembers?.trim());
}
