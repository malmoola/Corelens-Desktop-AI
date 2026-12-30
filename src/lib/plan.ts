import { t } from '../i18n';
import type { Plan, PlanSlot, PlanStep } from './ipc';

/** A part of a plan with its steps, each with the number it is known by. */
export interface PlanPart {
  no: number;
  /** As the document names it, where every step of the part says the same. */
  name: string;
  steps: { step: PlanStep; n: number }[];
}

export function partsOf(plan: Plan): PlanPart[] {
  const out: PlanPart[] = [];
  plan.steps.forEach((step, i) => {
    const last = out[out.length - 1];
    if (last && last.no === step.partNo) last.steps.push({ step, n: i + 1 });
    else out.push({ no: step.partNo, name: (step.part ?? '').trim(), steps: [{ step, n: i + 1 }] });
  });
  return out;
}

/** The devices whose names are typed to approve: as Rust's `names_to_type`. */
export function namesToType(plan: Plan): string[] {
  const out: string[] = [];
  for (const s of plan.steps) {
    if (plan.status === 'repair' && !(s.repair && s.status === 'pending')) continue;
    if (s.warnings.length > 0 && !out.some((d) => d.toLowerCase() === s.target.toLowerCase())) out.push(s.target);
  }
  return out;
}

export function secretLabel(slot: PlanSlot): string {
  return t('plan.secretFor', { count: slot.steps.length, name: slot.name, steps: slot.steps.join(', ') });
}

/**
 * Whether the card reminds the engineer to close what was opened for the
 * work: the plan had a step for a Windows server and has ended, done,
 * stopped or taken back.
 */
export function remindsToCloseAccess(plan: Plan): boolean {
  return ['done', 'stopped', 'takenBack', 'interrupted'].includes(plan.status)
    && plan.steps.some((s) => s.transport === 'https' || s.transport === 'http');
}

const FENCE = '```';

/** The plan and what became of it, as Markdown: pass or fail for each step. */
export function planReport(plan: Plan): string {
  const lines = [`# ${plan.title}`, '', plan.reason, '', `${t(`plan.status.${plan.status}`)} (${plan.id})`, ''];
  lines.push(`| ${t('plan.report.step')} | ${t('plan.report.device')} | ${t('plan.report.what')} | ${t('plan.report.result')} |`, '|---|---|---|---|');
  plan.steps.forEach((s, i) => {
    const cell = (x: string) => x.replace(/\|/g, '\\|').replace(/\s+/g, ' ').trim();
    lines.push(`| ${i + 1} | ${cell(s.target)} | ${cell(s.title)} | ${t(`plan.stepStatus.${s.status}`)}${s.message ? `: ${cell(s.message)}` : ''} |`);
  });
  if (plan.decisions.length) lines.push('', `## ${t('plan.decisions')}`, ...plan.decisions.map((d) => `- ${d}`));
  plan.steps.forEach((s, i) => {
    lines.push('', `## ${i + 1}. ${s.target}: ${s.title}`, t('plan.source', { source: s.source }));
    if (s.transport === 'https') lines.push(t('plan.transport.https'));
    if (s.transport === 'http') lines.push(t('plan.transport.http', { device: s.target }));
    const block = (title: string, text: string) => {
      if (text.trim()) lines.push('', title, '', FENCE, text.trimEnd(), FENCE);
    };
    block(t('plan.lines'), s.commands.join('\n'));
    block(t('plan.before'), s.before);
    block(t('plan.output'), s.output);
  });
  return `${lines.join('\n')}\n`;
}
