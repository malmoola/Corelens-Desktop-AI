import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';

import { applyEvent, CARRY_ON, changeIdOf, costNote, diagnosisIdOf, dollars, describeCall, deviceContext, isChatShortcut, itemsFromHistory, linkContext, parseTable, tokens, type ChatItem } from './aiChat';
import type { AiChatRow } from './ipc';

const row = (message: AiChatRow['message'], id = 1): AiChatRow => ({ id, atMs: 0, provider: 'anthropic', model: 'claude-opus-5-5', usage: { inputTokens: 0, outputTokens: 0 }, message });

describe('the chat panel', () => {
  it('pairs each tool call with its result and keeps the order', () => {
    const items = itemsFromHistory([
      row({ role: 'user', text: 'is SW1 ok?' }),
      row({ role: 'assistant', text: 'Checking.', provider: 'anthropic', calls: [{ id: 't1', name: 'run_show_command', arguments: { target: 'SW1', command: 'show ip arp' } }] }),
      row({ role: 'tools', results: [{ id: 't1', name: 'run_show_command', content: 'SW1 (192.0.2.10) · Cisco IOS\nParsed with cisco_ios_show_ip_arp.textfsm (1 row(s)):\n{"ADDRESS":"192.0.2.1","INTERFACE":"Vlan10"}\nOutput (2 line(s)):\n...', isError: false }] }),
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
    expect(readFileSync(new URL('../../src-tauri/src/ai/chat.rs', import.meta.url), 'utf8')).toContain(`pub const CARRY_ON: &str = "${CARRY_ON}";`);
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

  it('reads no table where there is none, and no change where none is named', () => {
    expect(parseTable('Output (3 line(s)):\nfoo')).toBeNull();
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
    expect(linkContext('SW1', 'Gi1/0/1', 'RTR1', '')).toBe('link SW1 Gi1/0/1 to RTR1');
  });
});

describe('diagnosisIdOf', () => {
  it("reads the run from a run_diagnostic result's header, and nothing from other text", () => {
    expect(diagnosisIdOf('# Diagnosis — Example\n\nthe whole project · 2026-01-01 10:00 · run d1a2b3c4\n\n## Summary')).toBe('d1a2b3c4');
    expect(diagnosisIdOf('no run here')).toBeNull();
  });
});
