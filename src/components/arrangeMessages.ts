/**
 * What the status line says after an arrangement, in one place: the canvas
 * menu, the command palette and the toolbar strip all run the same layouts
 * and must describe the result the same way.
 */
import { t } from '../i18n';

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

export function arrangeByLayerMessage(r: Kept & { moved: number; tiers: number; scope?: 'selection' | 'page'; already?: boolean; wayOut?: boolean }): string {
  // Asked for again with everything where it would be put: it stands.
  if (r.already) return t(r.scope === 'selection' ? 'canvasTools.laidOutAlreadySelection' : 'canvasTools.laidOutAlready');
  if (r.moved === 0) return r.pinned > 0 ? t('canvasTools.arrangedAllPinned') : t('canvasTools.arrangedNothing');
  return [
    // The way out is spoken of where one is drawn.
    t(r.wayOut === false ? 'canvasTools.arrangedNoWayOut' : 'canvasTools.arranged', { devices: t('plural.device', { count: r.moved }), layers: t('plural.layer', { count: r.tiers }) }),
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

export function tidyMessage(r: { moved: number; rows: number; locked: number; noRows?: boolean }): string {
  // A mesh or a star is no rows: what it says is then not that they are straight.
  if (r.moved === 0) return t(r.noRows ? 'canvasTools.tidyNoRows' : 'canvasTools.tidyNothing');
  const out = r.noRows ? t('canvasTools.tidiedNoRows', { devices: t('plural.device', { count: r.moved }) }) : t('canvasTools.tidied', { devices: t('plural.device', { count: r.moved }), rows: t('plural.row', { count: r.rows }) });
  return r.locked ? `${out} ${t('canvasTools.tidyLocked', { devices: t('plural.lockedDevice', { count: r.locked }) })}` : out;
}
