/**
 * What-if helpers: reading the fields the panel offers into the arguments
 * the commands take, how an ending and a cite are worded, and the Markdown
 * export. The answer is already made safe in Rust; nothing here adds data.
 */
import { t } from '../i18n';
import type { PathEnding, WhatIfAnswer, WhatIfCite, WhatIfFlow } from './ipc';

/** `DIST-1, DIST-2` or one per line: the names, trimmed, none empty. */
export function splitNames(text: string): string[] {
  return text.split(/[\n,]/).map((s) => s.trim()).filter(Boolean);
}

/** One link per line as `DEVICE interface` (or `DEVICE:interface`); a line without an interface is returned in `bad`. */
export function parseLinks(text: string): { links: { device: string; interface: string }[]; bad: string[] } {
  const links: { device: string; interface: string }[] = [];
  const bad: string[] = [];
  for (const raw of text.split('\n')) {
    const line = raw.trim();
    if (!line) continue;
    const m = /^(\S+?)(?::|\s+)(\S.*)$/.exec(line);
    if (m) links.push({ device: m[1]!, interface: m[2]!.trim() });
    else bad.push(line);
  }
  return { links, bad };
}

/** Flows of interest, one per line as `from to`; a line without both is returned in `bad`. */
export function parseFlows(text: string): { flows: { from: string; to: string }[]; bad: string[] } {
  const flows: { from: string; to: string }[] = [];
  const bad: string[] = [];
  for (const raw of text.split('\n')) {
    const line = raw.trim();
    if (!line) continue;
    const parts = line.split(/\s*(?:->|\s)\s*/).filter(Boolean);
    if (parts.length === 2) flows.push({ from: parts[0]!, to: parts[1]! });
    else bad.push(line);
  }
  return { flows, bad };
}

/** The lines of a proposed change, as pasted: blank lines dropped, indentation kept (it says which block a line is in). */
export function changeLines(text: string): string[] {
  return text.split('\n').map((l) => l.replace(/\s+$/, '')).filter((l) => l.trim() !== '');
}

export function endingLabel(e: PathEnding | undefined): string {
  if (!e) return t('whatif.ending.none');
  switch (e.kind) {
    case 'delivered': return t('whatif.ending.delivered', { where: e.device ?? e.endpoint?.switch ?? '' });
    case 'dropped': return t('whatif.ending.dropped', { at: e.at, reason: e.reason });
    case 'denied': return t('whatif.ending.denied', { at: e.at, policy: e.policy ?? '' });
    case 'unmanaged': return t('whatif.ending.unmanaged', { at: e.at });
    case 'insufficient': return t('whatif.ending.insufficient', { reason: e.reason });
    case 'loop': return t('whatif.ending.loop', { at: e.at });
  }
}

export const citeText = (c: WhatIfCite): string => `${c.device}: ${c.command} (${c.when})`;

/** A flow's ending before and after, the first path of each. */
export function flowEndings(f: WhatIfFlow): { before: string; after: string } {
  const join = (ps: WhatIfFlow['before']) => (ps.length === 0 ? endingLabel(undefined) : ps.map((p) => endingLabel(p.ending)).join('; '));
  return { before: join(f.before), after: join(f.after) };
}

export function resultLabel(f: WhatIfFlow): string {
  return f.result.kind === 'unjudged' ? t('whatif.result.unjudged', { reason: f.result.reason }) : t(`whatif.result.${f.result.kind}`);
}

/** A route's cite: a line of the change is proposed, not collected, and is said so. */
export const routeCite = (c: WhatIfCite): string => (c.proposed ? t('whatif.proposedCite') : citeText(c));

const cell = (s: string) => s.replace(/\|/g, '\\|').replace(/\n/g, ' ');

/** The answer as Markdown: limits and "k of n" first, then the rows, each with its cites. */
export function whatIfMarkdown(a: WhatIfAnswer, title: string, runNamed: string): string {
  const out: string[] = [`# ${title}`, ''];
  const partial = !!a.change && a.change.modelled < a.change.lines;
  out.push(`## ${t('whatif.limits')}`, '', ...a.limits.map((l) => `- ${l}`), '');
  if (a.change) {
    out.push(`## ${t('whatif.change.heading', { device: a.change.device })}`, '', `**${a.change.summary}**`, '');
    out.push(`- ${t('whatif.firewallNotModelled')}`, '');
    if (partial) out.push(t('whatif.change.notAll'), '');
    for (const e of a.change.edits) {
      const why = e.edits.flatMap((x) => (x.kind === 'unknown' ? [x.reason] : []));
      out.push(`- \`${e.line.trim()}\`: ${e.modelled ? t('whatif.line.modelled') : t('whatif.line.notModelled')}${e.note ? ` (${e.note})` : ''}${why.length ? `: ${why.join('; ')}` : ''}`);
    }
    out.push('');
    if (a.change.routes.length) {
      out.push(`## ${t('whatif.change.routes')}`, '');
      for (const r of a.change.routes) {
        out.push(`- ${t(`whatif.route.${r.change}`)} ${r.prefix} (${r.vrf}): \`${r.line.trim()}\` ${r.cites.map(routeCite).join('; ')}`);
      }
      out.push('');
    }
  } else {
    out.push(`## ${t('whatif.down.heading')}`, '');
    out.push(...a.down.devices.map((d) => `- ${d}`), ...a.down.links.map((l) => `- ${l.device} ${l.interface}`), '');
  }
  out.push(`${t('whatif.run', { run: runNamed })} ${t('whatif.times', { times: a.run.times })}`, '');
  out.push(`## ${t('whatif.prefixes.heading')}`, '');
  if (a.prefixes.length === 0) out.push(partial ? t('whatif.change.notAll') : t('whatif.prefixes.none'), '');
  else {
    out.push('| Device | VRF | Prefix | Loss | Cited |', '| --- | --- | --- | --- | --- |');
    for (const p of a.prefixes) out.push(`| ${cell(p.device)} | ${cell(p.vrf)} | ${cell(p.prefix)} | ${t(`whatif.loss.${p.loss}`)} | ${cell(p.cites.map(citeText).join('; '))} |`);
    out.push('');
  }
  out.push(`## ${t('whatif.flows.heading')}`, '');
  if (a.flows.length === 0) out.push(partial ? t('whatif.change.notAll') : t('whatif.flows.none'), '');
  else {
    out.push('| From | To | Result | Before | After | Cited |', '| --- | --- | --- | --- | --- | --- |');
    for (const f of a.flows) {
      const e = flowEndings(f);
      const cites = [...f.before, ...f.after].flatMap((p) => p.hops.flatMap((h) => h.cites)).map(citeText);
      out.push(`| ${cell(f.from)} | ${cell(f.to)} | ${cell(resultLabel(f))} | ${cell(e.before)} | ${cell(e.after)} | ${cell([...new Set(cites)].join('; '))} |`);
    }
    out.push('');
  }
  if (a.withheld.length) out.push(`## ${t('whatif.withheld')}`, '', ...a.withheld.map((w) => `- ${w}`), '');
  return out.join('\n');
}

/** What the panel's fields hold when the engineer asks the assistant. */
export type WhatIfAskFields = {
  mode: 'failure' | 'change';
  /** The run's id, which the tool takes, and its name, which a person reads. */
  run: string; runNamed: string;
  devices: string[]; links: { device: string; interface: string }[];
  device: string; lines: string[]; flows: { from: string; to: string }[];
};

/** The chat request for the same what-if: over the run the engineer picked (the newest only when none is), with the flows they entered. */
export function whatIfAskRequest(f: WhatIfAskFields): string {
  const run = f.run ? t('whatif.ask.onRun', { run: f.runNamed, id: f.run }) : t('whatif.ask.onNewest');
  const flows = f.flows.map((x) => `${x.from} -> ${x.to}`).join(', ') || '-';
  return f.mode === 'failure'
    ? t('whatif.ask.failure', { run, flows, devices: f.devices.join(', ') || '-', links: f.links.map((x) => `${x.device} ${x.interface}`).join(', ') || '-' })
    : t('whatif.ask.change', { run, flows, device: f.device, lines: f.lines.join('\n') });
}
