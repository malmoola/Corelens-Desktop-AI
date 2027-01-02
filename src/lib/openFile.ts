/**
 * Opening a file or showing its folder, from a path a project carries.
 *
 * A path on another computer is asked about first, with that computer's
 * name: a project can come from anyone, and the system offers the person's
 * own login to any computer it opens a file from. The backend says which
 * paths those are, and touches none of them before the yes.
 */
import { t } from '../i18n';
import { confirmInApp } from './ask';
import { ipc } from './ipc';

export async function openFile(path: string, reveal: boolean): Promise<void> {
  const server = await ipc.openAttachment(path, reveal, false);
  if (typeof server !== 'string' || !server) return;
  const yes = await confirmInApp(t('openFile.network', { server, path }), { yes: t('openFile.networkYes'), no: t('ask.cancel'), danger: true });
  if (yes) await ipc.openAttachment(path, reveal, true);
}
