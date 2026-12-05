/**
 * Running ELK off the window's thread.
 *
 * ELK is a large compiled library, and a layout of a few thousand devices
 * takes seconds. Run on the page it would hold the window still for all of
 * them, so it runs in a Web Worker: elkjs ships one (`elk-worker.min.js`),
 * which is loaded as a file of its own, unmodified, the first time a layout
 * is asked for. A run can be stopped, and is stopped by itself after a
 * time limit; either way the worker is ended, which is the only way to stop
 * ELK part way, and the next run starts a fresh one.
 */
import type { ElkGraphNode } from './elkLayout';

/** The part of elkjs's `ELK` used here. */
export interface ElkEngine {
  layout(graph: ElkGraphNode): Promise<ElkGraphNode>;
  terminateWorker(): void;
}

/** Why a run ended without an answer. */
export class ElkStopped extends Error {
  constructor(readonly reason: 'stopped' | 'timeout') {
    super(reason === 'stopped' ? 'The layout was stopped.' : 'The layout took too long and was stopped.');
    this.name = 'ElkStopped';
  }
}

/** ELK in a worker of its own, loaded when first wanted. */
async function workerEngine(): Promise<ElkEngine> {
  const [{ default: ELK }, { default: workerUrl }] = await Promise.all([
    import('elkjs/lib/elk-api.js'),
    import('elkjs/lib/elk-worker.min.js?url'),
  ]);
  return new ELK({ workerUrl }) as unknown as ElkEngine;
}

let makeEngine: () => Promise<ElkEngine> = workerEngine;

/** Replaces how the engine is made, for tests that run ELK without a
 *  browser. Returns the previous maker. */
export function setElkEngine(make: () => Promise<ElkEngine>): () => Promise<ElkEngine> {
  const before = makeEngine;
  makeEngine = make;
  return before;
}

/**
 * Lays out a graph, or rejects with `ElkStopped` when `signal` is aborted
 * or `timeoutMs` passes first. Anything ELK itself throws is passed on.
 */
export async function runElk(graph: ElkGraphNode, options: { signal?: AbortSignal; timeoutMs: number }): Promise<ElkGraphNode> {
  if (options.signal?.aborted) throw new ElkStopped('stopped');
  const engine = await makeEngine();
  let timer: ReturnType<typeof setTimeout> | undefined;
  let onAbort: (() => void) | undefined;
  try {
    return await new Promise<ElkGraphNode>((resolve, reject) => {
      timer = setTimeout(() => reject(new ElkStopped('timeout')), options.timeoutMs);
      onAbort = () => reject(new ElkStopped('stopped'));
      if (options.signal?.aborted) onAbort();
      options.signal?.addEventListener('abort', onAbort, { once: true });
      engine.layout(graph).then(resolve, reject);
    });
  } finally {
    if (timer !== undefined) clearTimeout(timer);
    if (onAbort) options.signal?.removeEventListener('abort', onAbort);
    // A worker per run: a stopped one may still be busy, and an idle one
    // holds the whole library in memory for nothing.
    try {
      engine.terminateWorker();
    } catch {
      // Already gone.
    }
  }
}
