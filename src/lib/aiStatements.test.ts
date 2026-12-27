import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import { en } from '../i18n/en';
import { readText } from './sourceText.fixture';

/**
 * What the application and its documents say the AI features send, held to
 * what the code does.
 *
 * Three sentences once said more than was true: that only the sections a
 * search returns reach a provider, that with Ollama nothing leaves the
 * computer, and that nothing is sent to a device before a change is
 * approved. A document can be read whole and its name listed; Ollama's
 * address can be another machine; and Corelens logs in and reads the running
 * configuration to draw the diff a person approves. Each sentence is pinned
 * here in the form that is true, and the form that was not may not return.
 */
const root = fileURLToPath(new URL('../..', import.meta.url));
const read = (p: string) => readText(`${root}/${p}`).replace(/\s+/g, ' ');

/** The documents that describe the AI features to a person deciding whether
 *  to turn them on. Release notes are history and are not rewritten. */
const DOCUMENTS = ['README.md', 'docs/AI-CHAT.md', 'docs/MCP.md', 'docs/PRIVACY.md'];
const catalogue = Object.values(en)
  .map((v) => (typeof v === 'string' ? v : Object.values(v).join(' ')))
  .join('\n');
const everywhere = (): [string, string][] => [['the application', catalogue], ...DOCUMENTS.map((d): [string, string] => [d, read(d)])];

describe('what is said of the documents a model can read', () => {
  it('nowhere says that only the sections a search finds are sent', () => {
    for (const [where, text] of everywhere()) {
      expect(text, where).not.toMatch(/only the sections (a search returns|found) are sent/i);
    }
  });

  it('says in Settings that a document can be read whole and its name listed', () => {
    const intro = en['docs.intro'];
    expect(intro).toMatch(/sections a search finds/);
    expect(intro).toMatch(/whole or in part/);
    expect(intro).toMatch(/names/);
    expect(intro).toMatch(/never writes to these folders/);
  });

  it('says the same in the chat guide and the README', () => {
    for (const doc of ['docs/AI-CHAT.md', 'README.md']) {
      const text = read(doc);
      expect(text, doc).toMatch(/sections a search finds/);
      expect(text, doc).toMatch(/whole or in part/);
      expect(text, doc).toMatch(/documents' names/);
    }
  });
});

describe('what is said of Ollama', () => {
  it('nowhere says that with Ollama nothing leaves the computer', () => {
    for (const [where, text] of everywhere()) {
      expect(text, where).not.toMatch(/with ollama,? nothing leaves/i);
    }
  });

  it('says in the chat guide that it holds only while the address is this computer', () => {
    expect(read('docs/AI-CHAT.md')).toMatch(/While Ollama's address is this computer, which it is unless you change it, none of it leaves the computer/);
  });
});

describe('asking before a question goes to an AI provider', () => {
  const component = (name: string) => readText(`${root}/src/components/${name}`);

  it('asks where questions may go, names the place and says what a question carries', () => {
    const question = en['aiAgree.chat'];
    expect(question).toMatch(/^Send to \{where\}\?/);
    expect(question).toMatch(/what you ask/);
    expect(question).toMatch(/configuration, command output and the text of your documents/);
    expect(question).toMatch(/removed first/);
    expect(question).toMatch(/Nothing goes to Ritaj LLC\.$/);
  });

  // What the tools can return is more than names and addresses, and a
  // person agrees to what the question lists: the project's own details,
  // what is written on a device, what was found, and the documents.
  it('lists in both questions, and under both switches, what is given', () => {
    for (const key of ['aiAgree.chat', 'aiAgree.assistants'] as const) {
      const question = en[key];
      for (const part of [/project’s name, customer, site and ticket/, /serial numbers and notes/, /findings and diagnosis reports/, /the text of your documents/]) {
        expect(question, key).toMatch(part);
      }
    }
    expect(en['aiAgree.assistants']).toMatch(/from the open project, from your devices and from your documents folders/);
    for (const key of ['ai.data', 'aiSettings.data'] as const) {
      expect(en[key], key).toMatch(/the project’s details, device names, addresses and notes, findings, configuration, command output and the text of your documents/);
    }
  });

  it('calls Ollama this computer only while its address is', () => {
    expect(en['aiSettings.optLocal']).toMatch(/on this computer/);
    expect(en['aiSettings.optAway']).toMatch(/on another machine/);
    expect(component('AiSettings.tsx')).toContain("isThisComputer((p === 'ollama' ? settings.ollamaBaseUrl : settings.localBaseUrl) ?? '') ? 'aiSettings.optLocal' : 'aiSettings.optAway'");
    expect(read('docs/MCP.md')).not.toMatch(/Let Claude use Corelens/);
  });

  it('says of assistants that they pass on what they are given', () => {
    const question = en['aiAgree.assistants'];
    expect(question).toMatch(/^Let AI assistants on this computer use Corelens\?/);
    expect(question).toMatch(/passes that on to its own AI provider/);
  });

  it('turns nothing on from the tick alone', () => {
    const settings = component('AiSettings.tsx');
    // The switches go through the question, never straight to the setting.
    expect(settings).not.toMatch(/set\('aiChatEnabled', e\.target\.checked/);
    expect(settings).not.toMatch(/onChange=\{\(e\) => void set\('aiProvider'/);
    expect(settings).toContain('agreeToSend(settings, p, ');
    expect(settings).toContain('agreeToSend(settings, id, ');
    // What the question named is written down before it is asked and is
    // what Rust is told, and a step that failed is not followed by the next.
    expect(settings).toContain("if (!(await set('aiChatAgreed', named))) return;");
    expect(settings).toContain("if (!(await set('aiProvider', id))) return;");
    expect(settings).not.toMatch(/set\('aiChatAgreed', '1'\)/);
    expect(component('AiChat.tsx')).not.toMatch(/aiSettingSet\('aiChatAgreed', '1'\)/);
    expect(settings).toContain('if (on && !(await agreeToAssistants())) return;');
    // And a question is not sent where nobody agreed to what is chosen now.
    expect(component('AiChat.tsx')).toMatch(/now\.chatEnabled && !now\.agreed/);
  });

  it('does not say that nothing at all goes out before the question', () => {
    // Test connection and Refresh models carry a provider's key to its
    // address when pressed. What is asked about is a question going out.
    for (const [where, text] of everywhere()) {
      expect(text, where).not.toMatch(/asked before anything goes to an AI provider|ask before anything goes to a provider/i);
    }
    expect(read('docs/PRIVACY.md')).toMatch(/Test connection\* and \*Refresh models\* send it there when you press them, with nothing of your project or your conversation/);
  });

  it('says so in the privacy policy', () => {
    const policy = read('docs/PRIVACY.md');
    expect(policy).toMatch(/You are asked first\./);
    expect(policy).toMatch(/asked again when you choose another provider or change its address/);
  });
});

describe('what is said of a change before it is approved', () => {
  it('nowhere says that nothing is sent to a device until the approval', () => {
    for (const [where, text] of everywhere()) {
      expect(text, where).not.toMatch(/nothing is sent (to a device )?until you approve/i);
    }
  });

  it('says where an assistant is turned on that the device is read first and only configuration commands wait', () => {
    const intro = en['ai.intro'];
    expect(intro).toMatch(/reads the device’s running configuration/);
    expect(intro).toMatch(/no configuration command is sent to a device until you approve it here/);
  });

  it('says in the approval dialog that it is the configuration commands that wait', () => {
    expect(en['changes.from']).toMatch(/No configuration command is sent to a device until you approve it\./);
  });

  it('says of a fix plan that it is the commands of a step that wait', () => {
    expect(en['diagnose.reviewHint']).toMatch(/None of a step’s commands is sent before you do\./);
    expect(en['diagnose.reviewHint']).not.toMatch(/Nothing runs/);
  });

  it('says the same in the README and the assistants’ guide', () => {
    expect(read('README.md')).toMatch(/No configuration command is sent until you approve it there/);
    expect(read('docs/MCP.md')).toMatch(/deny, or let 10 minutes pass \(\*Settings → AI\*\), and no configuration command is sent\./);
  });
});

describe('what the chat guide says of its limits and of devices', () => {
  const chat = () => read('docs/AI-CHAT.md');
  const rust = (p: string) => readText(`${root}/${p}`);
  const component = (name: string) => rust(`src/components/${name}`);

  it('gives the tool limit the code has, and no setting for it', () => {
    const limit = /DEFAULT_MAX_TOOL_CALLS: usize = (\d+);/.exec(rust('src-tauri/src/ai/chat.rs'))?.[1];
    expect(limit).toBeDefined();
    expect(chat()).toMatch(new RegExp(`at most ${limit} tools`));
    expect(chat()).not.toMatch(/unless \*Settings/);
    expect(chat()).not.toMatch(/tools \(\*Settings\*\)/);
    expect(component('AiSettings.tsx')).not.toMatch(/maxToolCalls|aiMaxToolCalls/);
  });

  it('says the chat reads a device without asking, that only a change waits, and that the bridge still needs an approved investigation', () => {
    // The code's rule: an investigation is required of the bridge alone.
    const needs = /fn needs_investigation\(source: &Source\) -> bool \{\s*matches!\(source, Source::Mcp \{ \.\. \}\)\s*\}/;
    expect(rust('src-tauri/src/mcp/mod.rs')).toMatch(needs);
    expect(chat()).toMatch(/Nothing is approved first and no dialog opens\./);
    expect(chat()).toMatch(/not one of them is sent until you approve them there/);
    expect(chat()).toMatch(/\*\*Also only with your approval\.\*\* A command that acts on a device without being configuration, such as `reload`, `clear`, `debug` or `delete`/);
    expect(chat()).toMatch(/assistants connected through the AI bridge \(`docs\/MCP\.md`\), which still reach a device only inside an investigation you approved/);
    expect(chat()).not.toMatch(/only inside an \*\*investigation\*\* you approved/);
    for (const tool of ['propose_investigation', 'close_investigation', 'run_show_command', 'run_diagnostic']) {
      expect(chat(), tool).toContain(`\`${tool}\``);
    }
    const idle = /IDLE_MS: i64 = (\d+) \* 60 \* 1000;/.exec(rust('src-tauri/src/mcp/investigations.rs'))?.[1];
    expect(chat()).toMatch(new RegExp(`after ${idle} minutes unused`));
    // Settings says the same rule, and the guides do.
    expect(en['aiSettings.chatRuleReads']).toMatch(/^Without asking: it reads the project and what was collected, runs read-only commands and diagnoses on your devices/);
    expect(en['aiSettings.chatRuleChanges']).toMatch(/^Only with your approval: anything that changes a device or a controller\. Before a single line is sent you are shown the exact lines, and nothing goes until you approve them\./);
    expect(en['aiSettings.chatRuleNever']).toMatch(/With your approval too: .*reload, clear, debug, delete/);
    expect(en['aiSettings.chatRuleKept']).toMatch(/An assistant connected through the AI bridge is still asked for an investigation you approve/);
    expect(component('AiSettings.tsx')).toMatch(/data-region="ai-chat-rule"/);
    for (const key of ['chatRuleTitle', 'chatRuleReads', 'chatRuleChanges', 'chatRuleNever', 'chatRuleKept']) {
      expect(component('AiSettings.tsx'), key).toContain(`t('aiSettings.${key}')`);
    }
    const guide = read('docs/USER_GUIDE.md');
    expect(guide).toMatch(/Ask AI reads your devices without asking you/);
    expect(guide).toMatch(/Only what changes a device or a controller waits for you\./);
    expect(read('docs/SECURITY-OVERVIEW.md')).toMatch(/An assistant connected through the AI bridge works only inside an investigation you approved/);
    // No guide may still say the chat needs an approved investigation.
    for (const [where, text] of [...everywhere(), ['docs/USER_GUIDE.md', guide] as [string, string]]) {
      expect(text, where).not.toMatch(/the only way the chat reaches a device/i);
      expect(text, where).not.toMatch(/Before the chat, or an assistant/);
    }
  });

  it('says a ping and a traceroute from a device are reads, with the bounds and the time limits the code holds them to', () => {
    const lists = rust('crates/corelens-catalog/src/allowlist.rs');
    const count = /PROBE_MAX_COUNT: u32 = (\d+);/.exec(lists)?.[1];
    const wait = /PROBE_MAX_WAIT_S: u32 = (\d+);/.exec(lists)?.[1];
    const size = /PROBE_MAX_SIZE: u32 = (\d+);/.exec(lists)?.[1];
    const show = rust('src-tauri/src/mcp/show.rs');
    const ping = /pub const PING: Duration = Duration::from_secs\((\d+)\);/.exec(show)?.[1];
    const traceroute = /pub const TRACEROUTE: Duration = Duration::from_secs\((\d+)\);/.exec(show)?.[1];
    for (const n of [count, wait, size, ping, traceroute]) expect(n).toBeDefined();
    for (const [where, text] of [['docs/AI-CHAT.md', chat()], ['docs/USER_GUIDE.md', read('docs/USER_GUIDE.md')]] as const) {
      expect(text, where).toContain(`at most ${count} probes, a timeout of at most ${wait} seconds, a packet of at most ${size} bytes`);
      expect(text, where).toContain('optionally a VRF and a source');
      expect(text, where).toMatch(/A flood, a sweep, a range,.* a record-route or source-route option and the extended ping that asks its questions one by one are refused/);
      expect(text, where).toContain(`ping is given ${ping} seconds and a traceroute ${traceroute}`);
    }
    // Settings and the investigation dialog say it of the chat and of an assistant over the bridge.
    expect(en['aiSettings.chatRuleReads']).toContain(`a ping or a traceroute from a device, to one target with at most ${count} probes`);
    expect(en['investigations.readOnly']).toContain(`a ping or a traceroute of at most ${count} probes among them`);
    expect(read('README.md')).toContain(`a ping or a traceroute from the device in a bounded form (one address or name, at most ${count} probes`);
    // A runbook's ping is no longer said to be left to the engineer.
    expect(chat()).not.toMatch(/exec\*\* steps \(clear, ping\)/);
  });
});
