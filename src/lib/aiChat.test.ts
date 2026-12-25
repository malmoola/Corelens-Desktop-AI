import { describe, expect, it } from 'vitest';

import { applyEvent, canCarryOn, CARRY_ON, changeIdOf, costNote, diagnosisIdOf, dollars, describeCall, deviceContext, devicesContext, groundingLine, isChatShortcut, itemsFromHistory, linkContext, parseTable, tokens, withoutUnsent, TERMINAL_NOTE_TAIL, type ChatItem } from './aiChat';
import { en } from '../i18n/en';
import type { AiChatRow } from './ipc';
import { readText } from './sourceText.fixture';

const row = (message: AiChatRow['message'], id = 1): AiChatRow => ({ id, atMs: 0, provider: 'anthropic', model: 'claude-opus-5-5', usage: { inputTokens: 0, outputTokens: 0 }, message });

describe('the chat panel', () => {
  it('pairs each tool call with its result and keeps the order', () => {
    const items = itemsFromHistory([
      row({ role: 'user', text: 'is SW1 ok?' }),
      row({ role: 'assistant', text: 'Checking.', provider: 'anthropic', calls: [{ id: 't1', name: 'run_show_command', arguments: { target: 'SW1', command: 'show ip arp' } }] }),
      row({ role: 'tools', results: [{ id: 't1', name: 'run_show_command', content: 'SW1 (192.0.2.10) · Cisco IOS\nParsed with cisco_ios_show_ip_arp.textfsm (1 row):\n{"ADDRESS":"192.0.2.1","INTERFACE":"Vlan10"}\nOutput (2 lines):\n...', isError: false }] }),
      row({ role: 'assistant', text: 'Yes.', provider: 'anthropic', calls: [] }),
    ]);
    expect(items.map((i) => i.kind)).toEqual(['user', 'assistant', 'tool', 'assistant']);
    const tool = items[2] as Extract<ChatItem, { kind: 'tool' }>;
    expect([tool.target, tool.command]).toEqual(['SW1', 'show ip arp']);
    expect(tool.table).toEqual({ columns: ['ADDRESS', 'INTERFACE'], rows: [['192.0.2.1', 'Vlan10']] });
  });

  it('shows what Corelens sent to have the assistant carry on as a notice, not as a question', () => {
    const items = itemsFromHistory(
      [
        row({ role: 'user', text: 'check SW1' }),
        row({ role: 'assistant', text: 'Let me check SW1.', provider: 'anthropic', calls: [] }),
        row({ role: 'user', text: `${CARRY_ON}You described a next step, or offered one, without taking it.` }),
        row({ role: 'assistant', text: 'Done.', provider: 'anthropic', calls: [] }),
      ],
      'carried on',
    );
    expect(items.map((i) => i.kind)).toEqual(['user', 'assistant', 'notice', 'assistant']);
    expect(items[2]).toEqual({ kind: 'notice', text: 'carried on', tone: 'info' });
    // The same mark Rust's chat writes.
    expect(readText(new URL('../../src-tauri/src/ai/chat.rs', import.meta.url))).toContain(`pub const CARRY_ON: &str = "${CARRY_ON}";`);
  });

  it('shows the marks of an answer again when the conversation is opened again', () => {
    const marks = { invented: ['ev:col-1/dev-a/3/arp/ffffffffffff'], uncitedSentences: ['The gateway is 192.0.2.1.'], mismatched: [{ sentence: 'On Gi1/0/9.', handles: ['ev:col-1/dev-a/3/arp/0123456789ab'], missing: ['Gi1/0/9'] }] };
    const answered = row({ role: 'assistant', text: 'Yes.', provider: 'anthropic', calls: [] }, 3);
    const items = itemsFromHistory([row({ role: 'user', text: 'q' }), { ...answered, grounding: marks }]);
    expect(items.map((i) => i.kind)).toEqual(['user', 'assistant', 'grounding']);
    expect(items[2]).toEqual({ kind: 'grounding', invented: marks.invented, uncited: marks.uncitedSentences, mismatched: marks.mismatched });
    // As the turn drew them: none where nothing was marked.
    expect(itemsFromHistory([answered]).map((i) => i.kind)).toEqual(['assistant']);
    expect(itemsFromHistory([{ ...answered, grounding: { invented: [], uncitedSentences: [], mismatched: [] } }]).map((i) => i.kind)).toEqual(['assistant']);
  });

  // What ended a turn early is kept with the conversation and drawn where
  // it happened: an error, a notice and a Stop were events only, so a chat
  // closed and opened again showed an answer that ended with no reason.
  it('draws what ended or interrupted a turn where it happened, from what is kept', () => {
    const items = itemsFromHistory(
      [
        row({ role: 'user', text: 'check every switch' }, 1),
        row({ role: 'assistant', text: 'Checking.', provider: 'anthropic', calls: [] }, 2),
        row({ role: 'user', text: 'and the core?' }, 5),
      ],
      'carried on',
      {
        notes: [
          { id: 6, atMs: 0, kind: 'error', text: 'Could not reach the provider: reset' },
          { id: 3, atMs: 0, kind: 'notice', text: 'The answer reached its length limit and was cut off.' },
          { id: 4, atMs: 0, kind: 'stopped', text: 'Stopped.' },
        ],
        stopped: 'Stopped (in the panel\'s words).',
      },
    );
    expect(items).toEqual([
      { kind: 'user', text: 'check every switch' },
      { kind: 'assistant', text: 'Checking.' },
      { kind: 'notice', text: 'The answer reached its length limit and was cut off.', tone: 'info' },
      { kind: 'notice', text: 'Stopped (in the panel\'s words).', tone: 'info' },
      { kind: 'user', text: 'and the core?' },
      { kind: 'notice', text: 'Could not reach the provider: reset', tone: 'error' },
    ]);
    // Carrying on is offered where the conversation ends on such a reason.
    expect(canCarryOn(items, 'Stopped.')).toBe(true);
    expect(canCarryOn(items.slice(0, 4), 'Stopped (in the panel\'s words).')).toBe(true);
    expect(canCarryOn(items.slice(0, 3), 'Stopped.')).toBe(false);
    expect(canCarryOn(items.slice(0, 2), 'Stopped.')).toBe(false);
    expect(canCarryOn([], 'Stopped.')).toBe(false);
  });

  it('does not offer to carry on a question asked from the terminal', () => {
    // As the record keeps it, and as the panel shows its own question.
    const kept = 'Explain these lines\n[Terminal: SW1, lines 10\u201342, sent with this question and not kept]';
    const shown = `Explain these lines\n${en['copilot.attached'].replace('{what}', 'SW1')}`;
    for (const text of [kept, shown]) {
      const items: ChatItem[] = [
        { kind: 'user', text },
        { kind: 'notice', text: 'Could not reach the provider: reset', tone: 'error' },
      ];
      expect(canCarryOn(items, 'Stopped.')).toBe(false);
      expect(canCarryOn([{ kind: 'user', text }, { kind: 'notice', text: 'Stopped.', tone: 'info' }], 'Stopped.')).toBe(false);
      // An ordinary question asked after it is carried on as any other.
      expect(canCarryOn([{ kind: 'user', text }, { kind: 'assistant', text: 'They are fine.' }, { kind: 'user', text: 'and the core?' }, items[1]!], 'Stopped.')).toBe(true);
    }
    // Words like the note's inside a question do not make it one.
    expect(canCarryOn([{ kind: 'user', text: 'Is what I typed sent with this question and not kept]' }, { kind: 'notice', text: 'x', tone: 'error' }], 'Stopped.')).toBe(true);
    // The Rust side refuses on the same words.
    expect(readText('src-tauri/src/ai/copilot.rs')).toContain(`pub const NOTE_TAIL: &str = "${TERMINAL_NOTE_TAIL}";`);
    expect(en['copilot.attached'].endsWith(TERMINAL_NOTE_TAIL)).toBe(true);
  });

  // A window loaded again in the middle of an answer: the reply so far is
  // in no kept message yet, and comes with the history.
  it('shows the reply a running turn is writing, and what it waits for', () => {
    const items = itemsFromHistory([row({ role: 'user', text: 'q' })], 'carried on', { streaming: 'SW1 is the access switch in rack 4, ', waiting: 'Trying again in 4 seconds' });
    expect(items).toEqual([
      { kind: 'user', text: 'q' },
      { kind: 'assistant', text: 'SW1 is the access switch in rack 4, ' },
      { kind: 'waiting', text: 'Trying again in 4 seconds', forYou: false },
    ]);
    // The rest of the reply joins what was shown.
    const ev = (e: object) => ({ projectId: 'p1', ...e }) as Parameters<typeof applyEvent>[1];
    const next = applyEvent(items, ev({ kind: 'text', text: 'uplinked to CORE1.' }));
    expect(next).toEqual([
      { kind: 'user', text: 'q' },
      { kind: 'assistant', text: 'SW1 is the access switch in rack 4, uplinked to CORE1.' },
    ]);
  });

  it('shows one line while a turn waits, and drops the part of an answer that is asked for again', () => {
    const ev = (e: object) => ({ projectId: 'p1', ...e }) as Parameters<typeof applyEvent>[1];
    let items: ChatItem[] = [{ kind: 'user', text: 'q' }];
    items = applyEvent(items, ev({ kind: 'waiting', message: 'Trying again in 2 seconds (attempt 2 of 7).', discard: false, forYou: false }));
    items = applyEvent(items, ev({ kind: 'waiting', message: 'Trying again in 4 seconds (attempt 3 of 7).', discard: false, forYou: false }));
    expect(items.map((i) => i.kind)).toEqual(['user', 'waiting']);
    items = applyEvent(items, ev({ kind: 'text', text: 'SW1 is the acc' }));
    expect(items.map((i) => i.kind)).toEqual(['user', 'assistant']);
    // The stream broke: what was shown of the answer goes, the wait is said.
    items = applyEvent(items, ev({ kind: 'waiting', message: 'Trying again', discard: true, forYou: false }));
    expect(items).toEqual([{ kind: 'user', text: 'q' }, { kind: 'waiting', text: 'Trying again', forYou: false }]);
    items = applyEvent(items, ev({ kind: 'text', text: 'SW1 is the access switch.' }));
    expect(items).toEqual([{ kind: 'user', text: 'q' }, { kind: 'assistant', text: 'SW1 is the access switch.' }]);
    // Waiting for the engineer's decision keeps what was written, and
    // ends when the tool answers.
    items = applyEvent(items, ev({ kind: 'toolCall', id: 'c1', name: 'propose_investigation', target: '', command: '' }));
    items = applyEvent(items, ev({ kind: 'waiting', message: 'Waiting for you', discard: false, forYou: true }));
    expect(items.at(-1)).toEqual({ kind: 'waiting', text: 'Waiting for you', forYou: true });
    items = applyEvent(items, ev({ kind: 'toolResult', id: 'c1', name: 'propose_investigation', isError: false, text: 'Approved.' }));
    expect(items.map((i) => i.kind)).toEqual(['user', 'assistant', 'tool']);
    // A stop that waits for a change to finish is said, and is no error.
    expect(applyEvent(items, ev({ kind: 'stopping', message: 'This stops as soon as the change has finished.' })).at(-1)).toEqual({ kind: 'notice', text: 'This stops as soon as the change has finished.', tone: 'info' });
  });

  it('takes a question whose sending was refused back out of the conversation', () => {
    const items: ChatItem[] = [{ kind: 'user', text: 'first' }, { kind: 'assistant', text: 'answer' }, { kind: 'user', text: 'second' }];
    expect(withoutUnsent(items, 'second')).toEqual(items.slice(0, 2));
    // Only the question just drawn, and only while it is the last thing.
    expect(withoutUnsent(items, 'first')).toBe(items);
    expect(withoutUnsent([...items, { kind: 'assistant', text: 'a' }], 'second')).toHaveLength(4);
  });

  it('builds a running turn from its events, text after a call starting a new answer', () => {
    let items: ChatItem[] = [{ kind: 'user', text: 'q' }];
    const ev = (e: object) => ({ projectId: 'p1', ...e }) as Parameters<typeof applyEvent>[1];
    items = applyEvent(items, ev({ kind: 'text', text: 'Let me ' }));
    items = applyEvent(items, ev({ kind: 'text', text: 'look.' }));
    items = applyEvent(items, ev({ kind: 'toolCall', id: 'c1', name: 'propose_config_change', target: 'SW1', command: 'interface Gi1/0/24 /  description X' }));
    items = applyEvent(items, ev({ kind: 'toolResult', id: 'c1', name: 'propose_config_change', isError: false, text: 'Change 1a2b3c4d (configuration change): approved and done.' }));
    items = applyEvent(items, ev({ kind: 'text', text: 'Done.' }));
    expect(items.map((i) => (i.kind === 'assistant' ? i.text : i.kind))).toEqual(['user', 'Let me look.', 'tool', 'Done.']);
    expect((items[2] as Extract<ChatItem, { kind: 'tool' }>).changeId).toBe('1a2b3c4d');
    expect(applyEvent(items, ev({ kind: 'error', message: 'Rate limited' })).at(-1)).toEqual({ kind: 'notice', text: 'Rate limited', tone: 'error' });
    // The check's marks come after the answer, and only where there is something to mark.
    expect(applyEvent(items, ev({ kind: 'grounding', invented: [], uncitedSentences: [], mismatched: [] }))).toBe(items);
    const marked = applyEvent(items, ev({ kind: 'grounding', invented: ['ev:col-1/dev-a/3/arp/ffffffffffff'], uncitedSentences: ['The gateway is 192.0.2.1.'], mismatched: [{ sentence: 'On Gi1/0/9.', handles: ['ev:col-1/dev-a/3/arp/0123456789ab'], missing: ['Gi1/0/9'] }] }));
    expect(marked.at(-1)).toEqual({ kind: 'grounding', invented: ['ev:col-1/dev-a/3/arp/ffffffffffff'], uncited: ['The gateway is 192.0.2.1.'], mismatched: [{ sentence: 'On Gi1/0/9.', handles: ['ev:col-1/dev-a/3/arp/0123456789ab'], missing: ['Gi1/0/9'] }] });
  });

  it('names a batch by its devices and a proposal by its lines', () => {
    expect(describeCall({ batch: [{ target: 'A' }, { target: 'B' }], commands: [] })).toEqual({ target: 'A, B', command: '' });
    expect(describeCall({ target: 'SW1', commands: ['interface Gi1/0/1', ' shutdown'] })).toEqual({ target: 'SW1', command: 'interface Gi1/0/1 /  shutdown' });
    expect(describeCall({ query: 'Vlan10' })).toEqual({ target: '', command: 'Vlan10' });
  });

  it('reads the rows of an answer in this version\'s words and an earlier one\'s', () => {
    const table = { columns: ['A'], rows: [['1']] };
    const said = (rows: string) => `Parsed with x.textfsm (${rows}):\n{"A":"1"}\nOutput (1 line):\nx`;
    for (const rows of ['1 row', '2 rows', '1 row(s)']) expect(parseTable(said(rows))).toEqual(table);
  });

  it('reads no table where there is none, and no change where none is named', () => {
    expect(parseTable('Output (3 lines):\nfoo')).toBeNull();
    expect(changeIdOf('the vault in Corelens is locked')).toBeNull();
  });

  it('counts tokens briefly and opens on Ctrl+Shift+A only', () => {
    expect([tokens(950), tokens(12_345), tokens(250_000)]).toEqual(['950', '12.3k', '250k']);
    expect([dollars(0), dollars(400), dollars(9_999), dollars(10_000), dollars(1_234_567)]).toEqual(['$0', '$0.0004', '$0.0100', '$0.01', '$1.23']);
    const words = { unknown: 'price not known', cached: (n: string) => `${n} from cache` };
    expect(costNote({ costMicros: 7_200, cacheReadTokens: 9_000 }, words)).toBe(', 9.0k from cache, $0.0072');
    expect(costNote({ costMicros: null }, words)).toBe(', price not known');
    expect(costNote({}, words)).toBe('');
    expect(isChatShortcut({ key: 'A', ctrlKey: true, metaKey: false, shiftKey: true, altKey: false })).toBe(true);
    expect(isChatShortcut({ key: 'a', ctrlKey: true, metaKey: false, shiftKey: false, altKey: false })).toBe(false);
  });

  it('names a device by its primary address and a link by both ends', () => {
    expect(deviceContext({ label: 'SW1', addresses: [{ address: '192.0.2.9' }, { address: '192.0.2.10', isPrimary: true }] })).toBe('device SW1 (192.0.2.10)');
    expect(deviceContext({ hostname: 'rtr1.example.test' })).toBe('device rtr1.example.test');
    expect(deviceContext({ label: 'Server room', deviceType: 'zone' })).toBe('section Server room');
    expect(deviceContext({ label: 'Provider', deviceType: 'cloud', addresses: [{ address: '203.0.113.9' }] })).toBe('cloud Provider (203.0.113.9)');
    expect(linkContext('SW1', 'Gi1/0/1', 'RTR1', '')).toBe('link SW1 Gi1/0/1 to RTR1');
  });

  it('names several devices each the way one is, and counts those past a screenful', () => {
    const sw = (n: number) => ({ label: `SW${n}`, addresses: [{ address: `192.0.2.${n}`, isPrimary: true }] });
    expect(devicesContext([sw(1), { label: 'RTR1' }, sw(3)])).toBe('devices SW1 (192.0.2.1), RTR1, SW3 (192.0.2.3)');
    // One device is a device, not a list of one.
    expect(devicesContext([sw(1)])).toBe('device SW1 (192.0.2.1)');
    const many = Array.from({ length: 23 }, (_, i) => ({ label: `SW${i + 1}` }));
    const said = devicesContext(many);
    expect(said.startsWith('devices SW1, SW2, ')).toBe(true);
    expect(said.endsWith('SW20 and 3 more')).toBe(true);
    expect(devicesContext(many, 2)).toBe('devices SW1, SW2 and 21 more');
  });
});

describe('the evidence check under an answer', () => {
  const miss = (n: number) => Array.from({ length: n }, (_, i) => ({ sentence: `s${i}`, handles: ['ev:col-1/dev-a/3/arp/0123456789ab'], missing: ['Gi1/0/9'] }));
  const many = (n: number) => Array.from({ length: n }, (_, i) => `x${i}`);

  it('is one line however many marks it has, naming only the kinds it found', () => {
    const all = groundingLine({ invented: many(10), uncited: many(35), mismatched: miss(9) });
    expect(all).toBe('Evidence check: 10 citations no tool returned, 35 statements naming something not in this conversation\u2019s results, 9 statements their cited rows do not hold. Open for the details.');
    expect(all).not.toContain('\n');
    expect(groundingLine({ invented: [], uncited: many(1), mismatched: [] })).toBe('Evidence check: 1 statement naming something not in this conversation\u2019s results. Open for the details.');
    expect(groundingLine({ invented: many(1), uncited: [], mismatched: miss(1) })).toBe('Evidence check: 1 citation no tool returned, 1 statement its cited row does not hold. Open for the details.');
  });

  it('is drawn closed, as one summary line that opens to the marks', () => {
    const panel = readText('src/components/AiChat.tsx');
    const at = panel.indexOf('function Grounding(');
    const body = panel.slice(at, panel.indexOf('\nfunction ', at + 1));
    expect(body).toMatch(/<details className="cv-ai-grounding" data-kind="grounding">\s*<summary data-field="grounding-line">\{groundingLine\(item\)\}<\/summary>/);
    // Never open by itself: the answer is what the engineer reads first.
    expect(body).not.toMatch(/<details[^>]*\bopen\b/);
  });
});

describe('diagnosisIdOf', () => {
  it("reads the run from a run_diagnostic result's header, and nothing from other text", () => {
    expect(diagnosisIdOf('# Diagnosis — Example\n\nthe whole project · 2026-01-01 10:00 · run d1a2b3c4\n\n## Summary')).toBe('d1a2b3c4');
    expect(diagnosisIdOf('no run here')).toBeNull();
  });
});
