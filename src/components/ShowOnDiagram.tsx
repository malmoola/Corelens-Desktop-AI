/**
 * A drawn device's name, as the way to it.
 *
 * A table that names a device (the inventory, the devices connected to a
 * switch, an address in the register, a neighbour) used to leave the person
 * to read the name and search for it on the diagram. Where the device is
 * drawn its name is a link: its page is brought in front, the device is
 * selected and the view moves to it, and a full screen in the way closes.
 * A device nobody drew stays plain text, since there is nowhere to go.
 */
import type { ReactNode } from 'react';

import { t } from '../i18n';
import { edgeOnPort, pageOfNode } from '../lib/onDiagram';
import { useStore } from '../state/store';

export interface DrawnPlace {
  pageId: string;
  nodeId: string;
}

export function ShowOnDiagram({
  place,
  name,
  port,
  onGo,
  children,
}: {
  /** Where the device is drawn, or null when it is not. */
  place: DrawnPlace | null | undefined;
  /** The device's name, for what the link says it does. */
  name: string;
  /** A port of it: the link drawn on that port is selected with it. */
  port?: string | null;
  /** Run before the view moves: a dialog in the way closes itself here. */
  onGo?: () => void;
  children?: ReactNode;
}) {
  const shown = children ?? name;
  if (!place) return <>{shown}</>;
  const title = port && port.trim() ? t('whereis.showPortHint', { name, port }) : t('whereis.showHint', { name });
  return (
    <button
      type="button"
      className="cv-link-btn cv-device-link"
      data-action="show-on-diagram"
      title={title}
      // Inside a row that is itself clicked or keyed: this is the link's
      // own, and the row's is not also done.
      onKeyDown={(e) => e.stopPropagation()}
      onClick={(e) => {
        e.stopPropagation();
        const s = useStore.getState();
        const page = s.doc.pages.find((p) => p.id === place.pageId);
        if (!page?.nodes.some((n) => n.id === place.nodeId)) {
          s.setStatusMessage(t('whereis.notDrawn', { name }));
          return;
        }
        onGo?.();
        s.revealOnCanvas(place.pageId, place.nodeId, edgeOnPort(page, place.nodeId, port));
      }}
    >
      {shown}
    </button>
  );
}

/** The same for a row that holds its device's id. */
export function DrawnDevice({
  nodeId,
  name,
  port,
  onGo,
  children,
}: {
  nodeId: string | null | undefined;
  name: string;
  port?: string | null;
  onGo?: () => void;
  children?: ReactNode;
}) {
  const pageId = useStore((s) => (nodeId ? pageOfNode(s.doc.pages).get(nodeId) : undefined));
  return (
    <ShowOnDiagram place={nodeId && pageId ? { pageId, nodeId } : null} name={name} port={port} onGo={onGo}>
      {children}
    </ShowOnDiagram>
  );
}
