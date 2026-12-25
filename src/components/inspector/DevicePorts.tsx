/**
 * The ports a device keeps for itself: where its SSH and its telnet answer
 * when that is not 22 and 23. Everything that logs in to the device dials
 * them (`lib/devicePort`).
 */
import { useEffect, useState } from 'react';

import { t } from '../../i18n';
import { deviceOfNode, knownDevices } from '../../lib/deviceNames';
import { keptPort, ownPort, USUAL_PORT, type LoginOver } from '../../lib/devicePort';
import { ipc } from '../../lib/ipc';
import { sshAddress } from '../../lib/sshLaunch';
import { useStore } from '../../state/store';
import type { DeviceNodeData } from '../../types/domain';
import { PortInput } from '../PortInput';

const FIELD = { ssh: 'sshPort', telnet: 'telnetPort' } as const;

/** Keeps a port on every drawing of the device, as one step to undo: a
 *  device drawn on two pages is logged in to in one place. */
export function keepDevicePort(nodeId: string, over: LoginOver, port: number | undefined): void {
  const store = useStore.getState();
  const device = deviceOfNode(knownDevices(store.doc), nodeId);
  const ids = new Set(device?.drawings.map((d) => d.node.id) ?? []);
  const drawn = store.doc.pages.flatMap((p) => p.nodes).filter((n) => ids.has(n.id));
  // Gone from the document, or keeps it already: nothing to undo.
  if (drawn.every((n) => (n.data as DeviceNodeData)[FIELD[over]] === port)) return;
  store.commitEdit(`node:${nodeId}:${FIELD[over]}`);
  useStore.setState((s) => ({
    doc: {
      ...s.doc,
      pages: s.doc.pages.map((page) =>
        page.nodes.some((n) => ids.has(n.id))
          ? {
              ...page,
              nodes: page.nodes.map((n) => {
                if (!ids.has(n.id)) return n;
                const data = { ...(n.data as DeviceNodeData) };
                if (port === undefined) delete data[FIELD[over]];
                else data[FIELD[over]] = port;
                return { ...n, data } as typeof n;
              }),
            }
          : page,
      ),
    },
    dirty: true,
  }));
}

/** The port a run last logged in to the device on at `address`, whether or
 *  not it keeps one: what an empty field stands for. Null where no run did,
 *  undefined until that is known. */
function useRunPort(nodeId: string, address: string, over: LoginOver): number | null | undefined {
  const projectId = useStore((s) => s.meta?.id);
  const runsEnded = useStore((s) => s.runsEnded);
  const [met, setMet] = useState<{ of: string; port: number | null } | null>(null);
  const of = `${nodeId}|${address}`;
  useEffect(() => {
    if (!projectId || !address) return;
    let live = true;
    void ipc.deviceRunPort(projectId, address, over === 'telnet', nodeId)
      .then((port) => { if (live) setMet({ of, port: typeof port === 'number' ? port : null }); })
      .catch(() => { if (live) setMet({ of, port: null }); });
    return () => { live = false; };
  }, [projectId, nodeId, address, of, over, runsEnded]);
  return met?.of === of ? met.port : undefined;
}

function OnePort({ nodeId, data, over }: { nodeId: string; data: DeviceNodeData; over: LoginOver }) {
  const run = useRunPort(nodeId, sshAddress(data), over);
  const usual = run ?? USUAL_PORT[over];
  const kept = ownPort(data, over);
  const project = useStore((s) => s.meta?.id);
  // Counted up as a port is taken, so the field shows what was kept of it:
  // nothing for the usual one.
  const [taken, setTaken] = useState(0);
  const keep = (port: number | undefined) => {
    // The field of a project closed while it was typed in.
    if (useStore.getState().meta?.id !== project) return;
    keepDevicePort(nodeId, over, port);
    setTaken((n) => n + 1);
  };
  return (
    <label className="cv-field" title={run ? t('inspector.port.fromRun', { port: run }) : undefined}>
      <span className="cv-field-label">{t(`inspector.port.${over}`)}</span>
      {/* The field is the device's: another device chosen is another field. */}
      <PortInput
        key={nodeId}
        field={`device-${over}-port`}
        value={kept}
        revision={taken}
        whenLeft
        placeholder={String(usual)}
        // Until the run's port is known, the one the device keeps is the
        // likeliest one: a discovery wrote it there.
        onChange={(port) => keep(keptPort(port, over, run === undefined ? kept : run))}
        onClear={() => keep(undefined)}
      />
    </label>
  );
}

export function DevicePorts({ nodeId, data }: { nodeId: string; data: DeviceNodeData }) {
  return (
    <>
      <div className="cv-row" data-region="device-ports">
        <OnePort nodeId={nodeId} data={data} over="ssh" />
        <OnePort nodeId={nodeId} data={data} over="telnet" />
      </div>
      <p className="cv-help">{t('inspector.port.hint')}</p>
    </>
  );
}
