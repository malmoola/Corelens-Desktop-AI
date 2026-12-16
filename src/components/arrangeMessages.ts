/**
 * What the status line says after an arrangement, in one place: the canvas
 * menu, the command palette and the toolbar strip all run the same layouts
 * and must describe the result the same way.
 */
import { t } from '../i18n';
import type { ElkLayoutOutcome } from '../state/store';

interface Kept {
  /** Locked devices left alone. */
  locked: number;
  /** Devices moved by hand since the last arrangement, left where they
   *  were put. */
  pinned: number;
}

function kept(r: Kept): string[] {
  const out: string[] = [];
  if (r.pinned) out.push(t('canvasTools.stayedPinned', { devices: t('plural.device', { count: r.pinned }) }));
  if (r.locked) out.push(t('canvasTools.stayedLocked', { devices: t('plural.lockedDevice', { count: r.locked }) }));
  return out;
}

export function arrangeByLayerMessage(r: Kept & { moved: number; tiers: number }): string {
  if (r.moved === 0) return r.pinned > 0 ? t('canvasTools.arrangedAllPinned') : t('canvasTools.arrangedNothing');
  return [
    t('canvasTools.arranged', { devices: t('plural.device', { count: r.moved }), layers: t('plural.layer', { count: r.tiers }) }),
    ...kept(r),
    t('canvasTools.undoHint'),
  ].join(' ');
}

export function layoutMessage(r: Kept & { moved: number; scope: 'selection' | 'page'; tooMany?: number; already?: boolean }): string {
  if (r.tooMany) return t('canvasTools.meshLimit', { limit: r.tooMany.toLocaleString() });
  // The same layout asked for again with nothing touched since: there was
  // plenty to lay out, and it stands as that layout left it.
  if (r.already) return t(r.scope === 'selection' ? 'canvasTools.laidOutAlreadySelection' : 'canvasTools.laidOutAlready');
  if (r.moved === 0) return r.pinned > 0 ? t('canvasTools.arrangedAllPinned') : t('canvasTools.laidOutNothing');
  return [
    t('canvasTools.laidOut', {
      devices: t('plural.device', { count: r.moved }),
      where: t(r.scope === 'selection' ? 'canvasTools.inSelection' : 'canvasTools.onPage'),
    }),
    ...kept(r),
    t('canvasTools.undoHint'),
  ].join(' ');
}

export function elkLayoutMessage(r: ElkLayoutOutcome): string {
  switch (r.outcome) {
    case 'busy':
      return t('canvasTools.elkBusy');
    case 'tooMany':
      return t('canvasTools.elkLimit', { limit: (r.limit ?? 0).toLocaleString(), count: (r.count ?? 0).toLocaleString() });
    case 'stopped':
      return t('canvasTools.elkStopped');
    case 'timeout':
      return t('canvasTools.elkTimeout', { seconds: r.seconds ?? 0 });
    case 'changed':
      return t('canvasTools.elkChanged');
    case 'failed':
      return t('canvasTools.elkFailed', { error: r.error ?? '' });
    case 'noRoom':
      return t('canvasTools.elkNoRoom');
    case 'done':
      break;
  }
  if (r.moved === 0) return r.pinned > 0 ? t('canvasTools.arrangedAllPinned') : t('canvasTools.laidOutNothing');
  const boxes = (r.sections ?? 0) + (r.sites ?? 0);
  return [
    t('canvasTools.elkDone', {
      devices: t('plural.device', { count: r.moved }),
      where: t(r.scope === 'selection' ? 'canvasTools.inSelection' : 'canvasTools.onPage'),
      layers: t('plural.layer', { count: r.tiers }),
    }),
    ...(boxes ? [t('canvasTools.elkBoxes', { boxes: t('plural.sectionOrSite', { count: boxes }) })] : []),
    ...(r.reordered ? [t('canvasTools.elkReordered')] : []),
    ...(r.crossings !== undefined && r.layerCrossings !== undefined && r.crossings > r.layerCrossings
      ? [t('canvasTools.elkMoreCrossings', { crossings: r.crossings.toLocaleString(), layer: r.layerCrossings.toLocaleString() })]
      : []),
    ...kept(r),
    t('canvasTools.undoHint'),
  ].join(' ');
}

export function tidyMessage(r: { moved: number; rows: number; locked: number }): string {
  if (r.moved === 0) return t('canvasTools.tidyNothing');
  const out = t('canvasTools.tidied', { devices: t('plural.device', { count: r.moved }), rows: t('plural.row', { count: r.rows }) });
  return r.locked ? `${out} ${t('canvasTools.tidyLocked', { devices: t('plural.lockedDevice', { count: r.locked }) })}` : out;
}
