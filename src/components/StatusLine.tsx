/**
 * The window's foot, where the dock is not there to be it.
 *
 * Results and refusals are reported in one line: a login that is missing, a
 * check that could not start, an export that failed, a project that was not
 * saved. That line was drawn inside the open dock and nowhere else. With a
 * full screen in front (the register, a tool, the guide) the dock is not
 * drawn at all, and what was reported was reported to nobody: a button
 * looked enabled and did nothing. Here it is drawn along the bottom of the
 * window for those screens. The folded dock carries it in its own strip, and
 * the open dock as before, so there is one of it on screen at a time.
 *
 * The foot is a row of the window and not a float over it: a float lay
 * over whatever the screen had along its bottom. It stands in for the
 * strip along the dock's bottom in the other things that strip does too.
 * The runs that are going have their lines here while a screen covers the
 * dock, each with its Cancel: they used to go to the top bar, which has
 * not the room, and gave them the project's name's and the save state's.
 * And it keeps the window's bottom right corner clear for the Ask AI
 * button where no dock strip does: under a full screen, and under the
 * diagram while the dock is in a window of its own (the stylesheet draws
 * it for that alone).
 *
 * The start screen has no dock either. What was reported there (a project
 * that could not be opened again after the page started over, one that is
 * not in local storage any more, what an import left out) was reported to
 * nobody, and the screen simply stood there. `onStart` draws the line on
 * that screen, whatever else is in front.
 */
import { useStore } from '../state/store';
import { JobsBar } from './JobsBar';
import { StatusShowInFolder } from './ShowInFolder';
import { StatusAway } from './StatusPanel';

export function StatusLine({ onStart = false }: { onStart?: boolean }) {
  const message = useStore((s) => s.statusMessage);
  const full = useStore((s) => s.registerOpen || s.helpOpen || s.toolsOpen);
  const detached = useStore((s) => s.dockDetached);
  const running = useStore((s) => s.jobs.length > 0);
  if (onStart) {
    return message && (
      <div className="cv-foot has-content" data-region="start-status">
        <div className="cv-panel-message" role="status" aria-live="polite">
          <span>{message}</span>
          <StatusShowInFolder />
          <StatusAway />
        </div>
      </div>
    );
  }
  // With the dock drawn in this window, its strip is the window's foot.
  if (!full && !detached) return null;
  // In a window of its own the dock is always drawn, and says it there.
  const said = detached ? null : message;
  // The runs' lines wherever a screen covers the diagram: the dock's own
  // window may be behind this one.
  const jobs = full && running;
  return (
    <div className={`cv-foot${said || jobs ? ' has-content' : ''}`} data-region="foot">
      {said && (
        <div className="cv-panel-message" role="status" aria-live="polite">
          <span>{said}</span>
          <StatusShowInFolder />
          <StatusAway />
        </div>
      )}
      {jobs && <JobsBar compact />}
    </div>
  );
}
