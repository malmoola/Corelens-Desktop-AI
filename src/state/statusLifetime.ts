/**
 * The status line's lifetime, wired to the window: what the store says, who
 * is at the window, and which runs start. The rules are `lib/statusLifetime`.
 */
import { dockWindow } from '../lib/dockWindow';
import { statusLifetime } from '../lib/statusLifetime';
import { activePage } from '../lib/pages';
import { statusOfDiagram, statusOfSelection, statusWrittenPath, useStore } from './store';

/** What counts as somebody being at the window. */
const INPUTS = ['pointermove', 'pointerdown', 'keydown', 'wheel'] as const;
/** The line wherever it is drawn, and the way to a folder beside it. */
const LINE = '.cv-panel-message, .cv-show-in-folder';

/** Whether the line is pointed at or holds the focus, in the main window or
 *  in the dock's own. */
function held(): boolean {
  for (const doc of [document, dockWindow()?.document]) {
    if (!doc) continue;
    for (const el of doc.querySelectorAll(LINE)) {
      if (el.matches(':hover') || el.contains(doc.activeElement)) return true;
    }
  }
  return false;
}

/** What is selected on the page, and which page that is. */
function chosenNow(): string {
  const { doc, selectedNodeId, selectedEdgeId } = useStore.getState();
  const page = activePage(doc);
  const marked = (all: readonly { id: string; selected?: boolean }[]) => all.filter((x) => x.selected).map((x) => x.id);
  return JSON.stringify([page.id, selectedNodeId, selectedEdgeId, marked(page.nodes), marked(page.edges)]);
}

/**
 * Starts timing what the status line says. Returns what stops it. Once per
 * window: the line is one, wherever it is drawn.
 */
export function installStatusLifetime(): () => void {
  // One act: what is done before the window gets to the next thing. Not a
  // length of time, which takes in whatever else ends within it.
  let act = 0;
  let under = false;
  const life = statusLifetime({
    now: () => Date.now(),
    act: () => {
      if (!under) {
        under = true;
        act += 1;
        setTimeout(() => { under = false; }, 0);
      }
      return act;
    },
    later: (run, ms) => window.setTimeout(run, ms),
    cancel: (timer) => window.clearTimeout(timer as number),
    held,
    clear: (message) => {
      // Only what was timed: something said since is another line.
      if (useStore.getState().statusMessage === message) useStore.getState().setStatusMessage(null);
    },
  });
  // What was selected when the line said so, once the act that selected it
  // is over: a selection is made in several steps, and the line is said
  // among them.
  let chosen: string | null = null;
  let toldOf = 0;
  const input = () => life.input();
  const listening = new Set<Window>();
  const listen = (w: Window | null) => {
    if (!w || listening.has(w)) return;
    listening.add(w);
    for (const type of INPUTS) w.addEventListener(type, input, { capture: true, passive: true });
  };
  listen(window);

  const start = useStore.getState();
  if (start.statusMessage !== null) life.said(start.statusMessage, statusWrittenPath(start) !== null, statusOfDiagram(start));
  const unsubscribe = useStore.subscribe((s, was) => {
    // Said, or said again in the same words: either way a line of its own,
    // timed from now and not from when the one before it was said.
    if (s.statusMessage !== was.statusMessage || s.statusSaid !== was.statusSaid) {
      life.said(s.statusMessage, statusWrittenPath(s) !== null, statusOfDiagram(s));
      chosen = null;
      const told = ++toldOf;
      if (statusOfSelection(s)) setTimeout(() => { if (told === toldOf) chosen = chosenNow(); }, 0);
    } else if (chosen !== null && (s.doc !== was.doc || s.selectedNodeId !== was.selectedNodeId || s.selectedEdgeId !== was.selectedEdgeId) && chosenNow() !== chosen) {
      chosen = null;
      life.untrue();
    }
    // The diagram of one project: a step on it, an undo or a redo of one,
    // or another of its pages.
    if (s.meta?.id === was.meta?.id && (s.past !== was.past || s.future !== was.future || s.doc.activePageId !== was.doc.activePageId)) {
      const redone = was.future.length > 0 && s.past !== was.past && s.future.length === was.future.length - 1;
      const back = s.future.length > was.future.length || redone || s.doc.activePageId !== was.doc.activePageId;
      life.stepped(back ? 'back' : 'on', statusWrittenPath(s) !== null);
    }
    // A run that was not in the list before, and is running.
    if (s.jobs !== was.jobs && s.jobs.some((j) => j.state === 'running' && !was.jobs.some((o) => o.id === j.id))) life.runStarted();
    // The dock in a window of its own is worked in like the main one; a
    // window that has closed is let go.
    if (s.dockDetached && !was.dockDetached) listen(dockWindow());
    if (!s.dockDetached && was.dockDetached) for (const w of [...listening]) if (w.closed) listening.delete(w);
  });
  return () => {
    unsubscribe();
    toldOf += 1;
    life.stop();
    for (const w of listening) {
      if (w.closed) continue;
      for (const type of INPUTS) w.removeEventListener(type, input, { capture: true });
    }
  };
}
