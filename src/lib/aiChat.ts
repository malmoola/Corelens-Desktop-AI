/**
 * The chat panel's view of a conversation: the transcript Rust keeps, and
 * the events of a turn as it runs, made into the items the panel draws —
 * what the engineer asked, what the model said, each tool it called with
 * its target and command, the rows a template parsed, and the proposals it
 * made.
 */
import { isShape, shapeWord } from './deviceKind';
import { t } from '../i18n';
import type { Suggestion } from './copilot';
import type { AiChatEvent, AiChatNote, AiChatRow, AiMismatch } from './ipc';

export type ChatItem =
  | { kind: 'user'; text: string }
  | { kind: 'assistant'; text: string }
  | {
      kind: 'tool';
      id: string;
      name: string;
      target: string;
      command: string;
      result: string | null;
      isError: boolean;
      table: Table | null;
      changeId: string | null;
    }
  | { kind: 'notice'; text: string; tone: 'info' | 'error' }
  /** What a running turn is waiting for: a request sent again after a
   *  wait, or the engineer's decision. It stands until the next thing
   *  happens and is never kept. */
  | { kind: 'waiting'; text: string; forYou: boolean }
  /** What the answer rests on, checked once the turn ended. */
  | { kind: 'grounding'; invented: string[]; uncited: string[]; mismatched: AiMismatch[] }
  /** What a terminal copilot answer suggested typing, classified. */
  | { kind: 'suggestions'; device: string | null; items: Suggestion[] };

export interface Table {
  columns: string[];
  rows: string[][];
}

/** What a call names: its device and its command, as the panel shows them. */
export function describeCall(args: Record<string, unknown>): { target: string; command: string } {
  const str = (v: unknown) => (typeof v === 'string' ? v : '');
  const batch = Array.isArray(args.batch) ? (args.batch as Record<string, unknown>[]) : [];
  const target = str(args.target) || batch.map((b) => str(b.target)).filter(Boolean).join(', ');
  const commands = Array.isArray(args.commands) ? (args.commands as unknown[]).map(str).filter(Boolean).join(' / ') : '';
  const command = str(args.command) || commands || str(args.query);
  return { target, command };
}

/** The rows a template parsed, from `run_show_command`'s result: the line
 *  `Parsed with … (N rows):` and one JSON object a line after it. An answer
 *  kept by an earlier version says `row(s)`. */
export function parseTable(result: string): Table | null {
  const lines = result.split('\n');
  const at = lines.findIndex((l) => /^Parsed with .+ \(\d+ row(?:s|\(s\))?\):$/.test(l.trim()));
  if (at < 0) return null;
  const objects: Record<string, unknown>[] = [];
  for (const line of lines.slice(at + 1)) {
    const t = line.trim();
    if (!t.startsWith('{')) break;
    try {
      const v = JSON.parse(t) as unknown;
      if (v && typeof v === 'object' && !Array.isArray(v)) objects.push(v as Record<string, unknown>);
    } catch {
      break;
    }
  }
  if (objects.length === 0) return null;
  const columns: string[] = [];
  for (const o of objects) for (const k of Object.keys(o)) if (!columns.includes(k)) columns.push(k);
  const cell = (v: unknown) => (v === null || v === undefined ? '' : Array.isArray(v) ? v.join(', ') : typeof v === 'object' ? JSON.stringify(v) : String(v));
  return { columns, rows: objects.map((o) => columns.map((c) => cell(o[c]))) };
}

/** The change a proposal's result names: `Change 1a2b3c4d (…`. */
export function changeIdOf(result: string): string | null {
  const m = /^Change ([0-9a-f]{8}) \(/m.exec(result);
  return m?.[1] ?? null;
}

/** The run a `run_diagnostic` result is the report of: its header line
 *  ends `· run d…`. */
export function diagnosisIdOf(result: string): string | null {
  const m = /· run (d[0-9a-z]+)\s*$/m.exec(result);
  return m?.[1] ?? null;
}

function toolItem(id: string, name: string, args: Record<string, unknown>): ChatItem {
  const { target, command } = describeCall(args);
  return { kind: 'tool', id, name, target, command, result: null, isError: false, table: null, changeId: null };
}

function withResult(item: ChatItem, text: string, isError: boolean): ChatItem {
  if (item.kind !== 'tool') return item;
  return { ...item, result: text, isError, table: isError ? null : parseTable(text), changeId: changeIdOf(text) };
}

/** How a message Corelens sent for the engineer begins, to have the
 *  assistant carry on (`CARRY_ON` in Rust's chat). */
export const CARRY_ON = '[Corelens: carry on] ';

/** The transcript as items, each call with its result beside it. A message
 *  Corelens sent to have the assistant carry on is a notice, not a
 *  question the engineer asked. */
export function itemsFromHistory(
  rows: AiChatRow[],
  carriedOn = 'Corelens asked the assistant to carry on.',
  more: { notes?: AiChatNote[]; stopped?: string; streaming?: string; waiting?: string | null } = {},
): ChatItem[] {
  const out: ChatItem[] = [];
  // What ended or interrupted a turn, each where it happened: a note is
  // kept in the same record as the messages and sits among them by its id.
  const notes = [...(more.notes ?? [])].sort((a, b) => a.id - b.id);
  const noteItem = (n: AiChatNote): ChatItem =>
    n.kind === 'stopped' ? { kind: 'notice', text: more.stopped ?? n.text, tone: 'info' } : { kind: 'notice', text: n.text, tone: n.kind === 'error' ? 'error' : 'info' };
  for (const row of rows) {
    while (notes[0] && notes[0].id < row.id) out.push(noteItem(notes.shift() as AiChatNote));
    const m = row.message;
    if (m.role === 'user' && m.text.startsWith(CARRY_ON)) out.push({ kind: 'notice', text: carriedOn, tone: 'info' });
    else if (m.role === 'user') out.push({ kind: 'user', text: m.text });
    else if (m.role === 'assistant') {
      if (m.text.trim()) out.push({ kind: 'assistant', text: m.text });
      for (const c of m.calls) out.push(toolItem(c.id, c.name, c.arguments));
      const g = row.grounding;
      // Drawn only where there is something to mark, as the turn drew it.
      if (g && g.invented.length + g.uncitedSentences.length + g.mismatched.length > 0) {
        out.push({ kind: 'grounding', invented: g.invented, uncited: g.uncitedSentences, mismatched: g.mismatched });
      }
    } else {
      for (const r of m.results) {
        const i = out.findIndex((it) => it.kind === 'tool' && it.id === r.id && it.result === null);
        const found = out[i];
        if (found) out[i] = withResult(found, r.content, r.isError);
      }
    }
  }
  for (const n of notes) out.push(noteItem(n));
  // A turn still running: the reply it is writing, as far as it has come,
  // and what it is waiting for.
  if (more.streaming) out.push({ kind: 'assistant', text: more.streaming });
  if (more.waiting) out.push({ kind: 'waiting', text: more.waiting, forYou: false });
  return out;
}

/** The items without the line that said what the turn was waiting for:
 *  the next thing has happened. */
export function withoutWaiting(items: ChatItem[]): ChatItem[] {
  return items.some((it) => it.kind === 'waiting') ? items.filter((it) => it.kind !== 'waiting') : items;
}

/** The newest question of the conversation taken back out, when it is the
 *  last thing in it: its sending was refused, so it was never asked. */
export function withoutUnsent(items: ChatItem[], question: string): ChatItem[] {
  const last = items[items.length - 1];
  return last && last.kind === 'user' && last.text === question ? items.slice(0, -1) : items;
}

/** Whether carrying on is offered: the conversation ends on the reason a
 *  turn stopped early (an error, or Stop), with or without the lines that
 *  came after it. */
export function canCarryOn(items: ChatItem[], stopped: string): boolean {
  const last = items[items.length - 1];
  if (!(last && last.kind === 'notice' && (last.tone === 'error' || last.text === stopped))) return false;
  // Not after a question from the terminal: its lines were sent once and
  // not kept, so it would be carried on without them.
  const asked = [...items].reverse().find((i) => i.kind === 'user');
  return !(asked && asked.kind === 'user' && isTerminalQuestion(asked.text));
}

/** How the note that stands for a terminal's lines ends, in the kept
 *  conversation and in the panel's own line (`copilot.attached`). */
export const TERMINAL_NOTE_TAIL = 'sent with this question and not kept]';

/** Whether a question shown in the panel was asked from the terminal: its
 *  last line is the note that stands for the lines sent with it. */
export function isTerminalQuestion(text: string): boolean {
  const lastLine = text.trimEnd().split('\n').pop() ?? '';
  return lastLine.startsWith('[Terminal: ') && lastLine.endsWith(TERMINAL_NOTE_TAIL);
}

/** The items after one event of a running turn. Text arriving after a
 *  tool call starts a new answer below it. */
export function applyEvent(all: ChatItem[], e: AiChatEvent): ChatItem[] {
  // Whatever happens next ends the wait that was shown.
  const items = withoutWaiting(all);
  switch (e.kind) {
    case 'waiting': {
      // The part of an answer that is asked for again is dropped: the
      // answer comes again from its start.
      const last = items[items.length - 1];
      const kept = e.discard && last && last.kind === 'assistant' ? items.slice(0, -1) : items;
      return [...kept, { kind: 'waiting', text: e.message, forYou: e.forYou }];
    }
    case 'stopping':
      return [...items, { kind: 'notice', text: e.message, tone: 'info' }];
    case 'text': {
      const last = items[items.length - 1];
      if (last && last.kind === 'assistant') return [...items.slice(0, -1), { kind: 'assistant', text: last.text + e.text }];
      return [...items, { kind: 'assistant', text: e.text }];
    }
    case 'toolCall':
      return [...items, { kind: 'tool', id: e.id, name: e.name, target: e.target, command: e.command, result: null, isError: false, table: null, changeId: null }];
    case 'toolResult': {
      const i = items.findIndex((it) => it.kind === 'tool' && it.id === e.id && it.result === null);
      const found = items[i];
      if (!found) return items;
      const next = items.slice();
      next[i] = withResult(found, e.text, e.isError);
      return next;
    }
    case 'grounding':
      // Drawn only where there is something to mark.
      if (e.invented.length + e.uncitedSentences.length + e.mismatched.length === 0) return items;
      return [...items, { kind: 'grounding', invented: e.invented, uncited: e.uncitedSentences, mismatched: e.mismatched }];
    case 'suggestions':
      return e.items.length === 0 ? items : [...items, { kind: 'suggestions', device: e.device, items: e.items }];
    case 'notice':
      return [...items, { kind: 'notice', text: e.message, tone: 'info' }];
    case 'error':
      return [...items, { kind: 'notice', text: e.message, tone: 'error' }];
    default:
      return items;
  }
}

/** Tokens as the header shows them: `12.3k in · 1.2k out`. */
export function tokens(n: number): string {
  return n >= 1000 ? `${(n / 1000).toFixed(n >= 100_000 ? 0 : 1)}k` : String(n);
}

/** Dollars from millionths of one, to the cent from a cent up and to a
 *  hundredth of a cent below. */
export function dollars(micros: number): string {
  if (micros === 0) return '$0';
  return micros >= 10_000 ? `$${(micros / 1e6).toFixed(2)}` : `$${(micros / 1e6).toFixed(4)}`;
}

/** What a turn or a conversation cost, as the token line ends: the price
 *  where it is known, that it is not where it is not, nothing for a usage
 *  that carries no word on cost (from before costs were kept). */
export function costNote(u: { costMicros?: number | null; cacheReadTokens?: number }, words: { unknown: string; cached: (n: string) => string }): string {
  const cached = u.cacheReadTokens ? `, ${words.cached(tokens(u.cacheReadTokens))}` : '';
  if (u.costMicros === undefined) return cached;
  return `${cached}, ${u.costMicros === null ? words.unknown : dollars(u.costMicros)}`;
}

/** The keyboard shortcut that opens and closes the panel: Ctrl+Shift+A
 *  (Cmd+Shift+A on a Mac), never while typing in a field. */
export function isChatShortcut(e: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'metaKey' | 'shiftKey' | 'altKey'>): boolean {
  return (e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && e.key.toLowerCase() === 'a';
}

/** What a question about a device is about: its name and the address
 *  Corelens reaches it on, as the tools name it. A section or another
 *  shape is said to be that, and is not looked for among the devices. */
export function deviceContext(data: { deviceType?: string; label?: string; hostname?: string; addresses?: { address?: string; isPrimary?: boolean }[] }): string {
  const name = (data.label || data.hostname || 'a device').trim();
  const addrs = data.addresses ?? [];
  const address = (addrs.find((a) => a.isPrimary) ?? addrs[0])?.address?.trim();
  const drawn = { type: 'device', data };
  const what = isShape(drawn) ? shapeWord(drawn) : 'device';
  return address ? `${what} ${name} (${address})` : `${what} ${name}`;
}

/** How many devices a question names before it says how many more. */
export const MAX_CONTEXT_DEVICES = 20;

/** What a question about several devices is about: each by its name and
 *  address, as one device is; past a screenful, how many more there are. */
export function devicesContext(devices: readonly Parameters<typeof deviceContext>[0][], limit = MAX_CONTEXT_DEVICES): string {
  if (devices.length === 1) return deviceContext(devices[0]!);
  const named = devices.slice(0, limit).map((d) => deviceContext(d).slice('device '.length));
  const more = devices.length - named.length;
  return `devices ${named.join(', ')}${more > 0 ? ` and ${more} more` : ''}`;
}

/** What a question about a link is about: both ends and their ports. */
export function linkContext(a: string, aPort: string | undefined, b: string, bPort: string | undefined): string {
  const end = (n: string, p?: string) => (p && p.trim() ? `${n} ${p.trim()}` : n);
  return `link ${end(a, aPort)} to ${end(b, bPort)}`;
}

/**
 * The evidence check of an answer in one line: how many of each mark it
 * left, the kinds with none left out. The statements themselves are behind
 * it, shown when the line is opened.
 */
export function groundingLine(g: { invented: string[]; uncited: string[]; mismatched: AiMismatch[] }): string {
  const marks = [
    g.invented.length > 0 ? t('aiChat.groundingInvented', { count: g.invented.length }) : '',
    g.uncited.length > 0 ? t('aiChat.groundingUncited', { count: g.uncited.length }) : '',
    g.mismatched.length > 0 ? t('aiChat.groundingMismatched', { count: g.mismatched.length }) : '',
  ].filter((m) => m !== '');
  return t('aiChat.groundingLine', { marks: marks.join(', ') });
}

/** The providers Rust sends nothing to without a key of theirs. Ollama
 *  takes none and a local AI server's is optional. */
export const KEYED_PROVIDERS = ['anthropic', 'openai', 'snowflake'] as const;
export type KeyedProvider = (typeof KEYED_PROVIDERS)[number];

/** Whether the provider chosen needs a key and the settings say none is
 *  kept. A provider they do not name is one the keychain could not be read
 *  for: whether it has a key is not known, and the question goes to Rust,
 *  which says what went wrong. */
export function lacksKey(settings: { provider: string; keys: Partial<Record<string, boolean>> }): boolean {
  return (KEYED_PROVIDERS as readonly string[]).includes(settings.provider) && settings.keys[settings.provider] === false;
}

/** Whether what Rust said when it refused a question is that no key is
 *  kept for the provider chosen: the chat already says that in its own
 *  words where the conversation begins, and does not say it twice. Any
 *  other refusal (a keychain that cannot be read among them) is shown. */
export function saysNoKey(refusal: string): boolean {
  return /^No [^.:]+ is kept yet\b/.test(refusal);
}
