/**
 * A change to the diagram an assistant's tool asked for, carried out in
 * this window.
 *
 * The backend checks the call and waits; the window, which holds the
 * diagram as it is now with whatever is not saved yet, works out the change
 * (`planEdit`, `planDraw`), writes it as one undo step, saves, and answers
 * with what it did or why it could not. Nothing here asks the person: a
 * change to the diagram touches no device and one Undo takes it back.
 *
 * The answer is for the assistant, in the words its other tools use. What
 * the person reads is the status line, from the catalogue.
 */
import { t } from '../i18n';
import { planEdit, type EditArgs } from './assistantDiagram';
import { planDraw, type DrawArgs } from './assistantDraw';
import { uid } from './id';
import { ipc, type DiagramRequest } from './ipc';
import { useStore } from '../state/store';
import type { TopologySource } from './topology';
import { runTime } from './lastRun';

export interface DiagramAnswer {
  ok: boolean;
  text: string;
}

const said = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The run a drawing is made from, as the review of a run reads it, with
 *  the time the run read its devices: what it read is as old as the run
 *  however often it is drawn, so drawing it again is no newer reading. */
async function sourceOf(args: DrawArgs, projectId: string): Promise<TopologySource & { readAt?: number }> {
  if (args.runKind === 'crawl') {
    const [r, listed] = await Promise.all([ipc.crawlRunResult(args.run), ipc.listCrawlRuns(projectId).catch(() => [])]);
    return { devices: r.devices, notVisited: r.notVisited, readAt: listed.find((x) => x.id === args.run)?.takenAt };
  }
  const [built, detail] = await Promise.all([
    ipc.collectionTopology(args.run, { collapseBundles: true, collapseStacks: true, placeholders: true, minConfidence: 0 }),
    ipc.collectionRun(args.run).catch(() => null),
  ]);
  return { devices: built.devices, notVisited: built.notVisited, readAt: detail?.run ? runTime(detail.run) : undefined };
}

export async function carryOut(req: DiagramRequest): Promise<DiagramAnswer> {
  const open = () => useStore.getState().meta?.id === req.projectId;
  const refuse = (why: string): DiagramAnswer => {
    useStore.getState().setStatusMessage(t('assistantDiagram.refused', { why }));
    return { ok: false, text: why };
  };
  if (!open()) return { ok: false, text: t('assistantDiagram.otherProject') };
  if (useStore.getState().refuseViewOnly()) return { ok: false, text: t('licence.viewOnly.refused') };

  let plan;
  if (req.tool === 'edit_diagram') {
    plan = planEdit(useStore.getState().doc, req.args as EditArgs, req.known, uid);
  } else {
    const args = req.args as unknown as DrawArgs;
    let source: TopologySource & { readAt?: number };
    try {
      source = await sourceOf(args, req.projectId);
    } catch (e) {
      return refuse(`Run ${args.run} could not be read: ${said(e)}`);
    }
    // The run took a moment to read: the diagram is taken as it is now.
    if (!open()) return { ok: false, text: t('assistantDiagram.otherProject') };
    plan = planDraw(useStore.getState().doc, source, args, req.known, req.projectId, uid);
  }
  if (!plan.ok) return refuse(plan.problems.join(' '));
  const store = useStore.getState();
  if (!plan.changed) {
    store.setStatusMessage(t('assistantDiagram.nothing', { page: plan.pageName }));
    return { ok: true, text: plan.summary };
  }
  if (!store.applyAssistantEdit(plan.doc)) return { ok: false, text: t('licence.viewOnly.refused') };
  store.setStatusMessage(
    'placed' in plan.counts
      ? t('assistantDiagram.edited', { page: plan.pageName, placed: plan.counts.placed, added: plan.counts.added, links: t('plural.link', { count: plan.counts.links }), removed: plan.counts.removed })
      : t('assistantDiagram.drew', { page: plan.pageName, devices: t('plural.device', { count: plan.counts.devices }), links: t('plural.link', { count: plan.counts.links }) }),
  );
  // A page just made, or just filled, is brought into view.
  store.requestFit();
  // Saved, so that every tool that reads the project reads what was drawn.
  let unsaved = '';
  try {
    await useStore.getState().saveProject({ auto: true });
    if (useStore.getState().saveConflict) unsaved = 'another window saved this project, and the engineer has to choose which copy to keep';
  } catch (e) {
    unsaved = said(e);
  }
  if (unsaved) {
    useStore.getState().setStatusMessage(t('assistantDiagram.notSaved', { why: unsaved }));
    return { ok: true, text: `${plan.summary} It is on the page in the window but not saved yet (${unsaved}), so get_diagram does not show it until the engineer saves.` };
  }
  return { ok: true, text: plan.summary };
}
