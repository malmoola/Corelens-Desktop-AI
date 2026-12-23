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

export interface DiagramAnswer {
  ok: boolean;
  text: string;
}

const said = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The run a drawing is made from, as the review of a run reads it. */
async function sourceOf(args: DrawArgs): Promise<TopologySource> {
  if (args.runKind === 'crawl') {
    const r = await ipc.crawlRunResult(args.run);
    return { devices: r.devices, notVisited: r.notVisited };
  }
  const built = await ipc.collectionTopology(args.run, { collapseBundles: true, collapseStacks: true, placeholders: true, minConfidence: 0 });
  return { devices: built.devices, notVisited: built.notVisited };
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
    let source: TopologySource;
    try {
      source = await sourceOf(args);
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
      ? t('assistantDiagram.edited', { page: plan.pageName, placed: plan.counts.placed, added: plan.counts.added, links: plan.counts.links, removed: plan.counts.removed })
      : t('assistantDiagram.drew', { page: plan.pageName, devices: plan.counts.devices, links: plan.counts.links }),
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
