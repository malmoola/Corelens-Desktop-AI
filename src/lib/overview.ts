/**
 * What a thing on the page is filled with in the overview.
 *
 * A device is a block, in its health's colour where the overview shows
 * health and there is one. A section or a boundary is no device: it is the
 * ground its devices stand on, so it is left open and drawn as an outline.
 * Filled, it was one grey block over everything inside it.
 */
import { canvasPalette, statusColors, type Ground } from '../theme';
import type { HealthStatus } from '../types/domain';
import { isContainer } from './deviceKind';

export function overviewColour(n: { type?: string; data?: unknown }, status: HealthStatus, ground: Ground): string {
  const palette = canvasPalette(ground);
  if (n.type === 'note') return palette.minimapNote;
  if (isContainer(n)) return 'transparent';
  return status === 'unknown' ? palette.minimapNode : statusColors(ground)[status];
}
