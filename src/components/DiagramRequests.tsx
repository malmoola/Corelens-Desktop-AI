/**
 * The diagram changes an assistant's tools asked for, made here: the window
 * holds the diagram, so the backend hands each change over and waits for
 * the answer. Nothing is drawn by this component; it carries the requests
 * out one at a time and says what came of each (`lib/diagramRequests.ts`).
 */
import { useEffect, useRef, useState } from 'react';

import { carryOut } from '../lib/diagramRequests';
import { ipc, type DiagramRequest } from '../lib/ipc';
import { useStore } from '../state/store';

export function DiagramRequests() {
  const projectId = useStore((s) => s.meta?.id ?? null);
  const [waiting, setWaiting] = useState<DiagramRequest[]>([]);
  /** Requests taken up, so one is never carried out twice. */
  const taken = useRef(new Set<string>());
  /** One at a time: each is planned on the diagram the last one left. */
  const line = useRef<Promise<void>>(Promise.resolve());

  useEffect(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    void ipc.onDiagramRequests(setWaiting).then((s) => {
      if (gone) s();
      else stop = s;
    });
    return () => {
      gone = true;
      stop?.();
    };
  }, []);

  // What is waiting when the window opens, and on every project opened.
  useEffect(() => {
    void ipc.diagramRequests().then(setWaiting).catch(() => {});
  }, [projectId]);

  useEffect(() => {
    for (const req of waiting) {
      if (taken.current.has(req.id)) continue;
      taken.current.add(req.id);
      line.current = line.current.then(async () => {
        let answer: { ok: boolean; text: string };
        try {
          answer = await carryOut(req);
        } catch (e) {
          answer = { ok: false, text: `The diagram could not be changed: ${e instanceof Error ? e.message : String(e)}` };
        }
        // The call may have ended meanwhile (stopped, or out of time).
        await ipc.diagramDone(req.id, answer.ok, answer.text).catch(() => {});
      });
    }
  }, [waiting]);

  return null;
}
