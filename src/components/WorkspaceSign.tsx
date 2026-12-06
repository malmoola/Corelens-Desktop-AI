import { useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, isDesktop } from '../lib/ipc';
import { onPrivacyChanged, workspaceOf, workspacePrivacy, workspaceSign, type WorkspaceSign as Sign } from '../lib/workspaces';
import { useStore } from '../state/store';

/**
 * The top bar's sign of what the open project's workspace allows: local
 * only (and which switch holds it), assistants allowed, or assistants kept
 * out. It reads the same switches Settings → AI shows and follows them as
 * they move, as the project is moved, and as another is opened.
 */
export function WorkspaceSign() {
  const projectId = useStore((st) => st.meta?.id ?? '');
  const [sign, setSign] = useState<Sign | null>(null);
  const [name, setName] = useState('');
  const [tick, setTick] = useState(0);
  useEffect(() => onPrivacyChanged(() => setTick((n) => n + 1)), []);
  useEffect(() => {
    if (!isDesktop || !projectId) {
      // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
      setSign(null);
      return;
    }
    let live = true;
    void (async () => {
      try {
        const tree = await ipc.listWorkspaces();
        const id = workspaceOf(tree, projectId);
        const [settings, ai] = await Promise.all([ipc.getWorkspaceSettings(id), ipc.aiSettings()]);
        if (!live) return;
        setSign(workspaceSign(workspacePrivacy(!!ai?.localOnlyApp, settings)));
        setName(tree.workspaces.find((w) => w.id === id)?.name ?? '');
      } catch {
        if (live) setSign(null);
      }
    })();
    return () => {
      live = false;
    };
  }, [projectId, tick]);
  if (!sign) return null;
  const label = t(`topbar.privacy.${sign.state}`);
  const why = sign.state === 'localOnly' ? t(sign.by === 'app' ? 'topbar.privacy.byApp' : 'topbar.privacy.byWorkspace', { name }) : t(`topbar.privacy.${sign.state}Hint`, { name });
  return (
    <span className={`cv-privacy-sign is-${sign.state}`} data-region="workspace-sign" data-state={sign.state} title={why}>
      {label}
    </span>
  );
}
