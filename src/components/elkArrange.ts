/**
 * Running the layered (ELK) layout from a menu: the status line says it is
 * working while ELK runs in its worker, and what came of it after.
 */
import { t } from '../i18n';
import { useStore } from '../state/store';
import { elkLayoutMessage } from './arrangeMessages';

export async function arrangeWithElk(): Promise<void> {
  if (useStore.getState().elkBusy) {
    useStore.getState().setStatusMessage(t('canvasTools.elkBusy'));
    return;
  }
  useStore.getState().setStatusMessage(t('canvasTools.elkRunning'));
  const project = useStore.getState().meta?.id;
  const r = await useStore.getState().elkLayout();
  // Closed, or another project opened, meanwhile: the run was stopped for
  // it, and its message belongs to neither.
  if (useStore.getState().meta?.id !== project) return;
  useStore.getState().setStatusMessage(elkLayoutMessage(r));
}
