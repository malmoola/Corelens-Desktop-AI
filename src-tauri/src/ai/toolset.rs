//! The tools a local model is told about: a short list, and the rest by
//! group when the work needs them.
//!
//! Every tool with its description and arguments comes to some twenty
//! thousand tokens, sent with every request. A provider in the cloud reads
//! that from its cache; a model on the engineer's own computer has it out
//! of the same few tens of thousands it needs for the document it follows
//! and the conversation, and chooses worse from fifty tools than from
//! twenty. So a local model starts with the tools of the everyday work and
//! one more, [`LOAD`], that adds a group. A group is also added when the
//! engineer's own words name it, and when the model calls a tool of it.
//!
//! What is open is read off the conversation each time, so a later question
//! has the groups an earlier one opened, and nothing is kept beside it.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::provider::{Message, ToolDef};

/// The tool that adds a group.
pub const LOAD: &str = "load_tools";

/// A group: its name, what it is for as the model is told, the words of
/// the engineer's that open it, and its tools.
struct Group {
    name: &'static str,
    what: &'static str,
    words: &'static [&'static str],
    tools: &'static [&'static str],
}

/// Every tool that is in no group here is one of the short list.
const GROUPS: &[Group] = &[
    Group {
        name: "meraki",
        what: "Meraki Dashboard: clients, wireless, switch ports, uplinks, events, and changes there",
        words: &["meraki", "ssid"],
        tools: &[
            "meraki_find_client",
            "meraki_client_health",
            "meraki_wireless_failures",
            "meraki_events",
            "meraki_dhcp_settings",
            "meraki_ssid_auth",
            "meraki_switch_port",
            "meraki_uplinks",
            "meraki_live_tool",
            "propose_api_change",
        ],
    },
    Group {
        name: "fmc",
        what: "Cisco FMC and the FTDs it manages: health, interfaces, deployment, rules, NAT, routes, VPN, HA, and changes there",
        words: &["fmc", "ftd", "firepower"],
        tools: &[
            "fmc_device_health",
            "fmc_interfaces",
            "fmc_deployment_state",
            "fmc_access_rules",
            "fmc_nat",
            "fmc_routes",
            "fmc_vpn_status",
            "fmc_ha_state",
            "propose_api_change",
        ],
    },
    Group {
        name: "ise",
        what: "Cisco ISE: failed authentications and sessions",
        words: &["ise", "802.1x"],
        tools: &["ise_auth_failures", "ise_sessions"],
    },
    Group {
        name: "diagram",
        what: "the diagram: read a page, draw and change devices and links, draw a discovery",
        words: &["diagram", "draw", "canvas", "map", "topology"],
        tools: &["get_diagram", "edit_diagram", "draw_discovery", "get_topology"],
    },
    Group {
        name: "discovery",
        what: "start a discovery run, follow it, read what it found",
        words: &["discover", "discovery", "crawl", "sweep", "scan"],
        tools: &[
            "propose_discovery",
            "get_discovery_status",
            "get_discovery_results",
            "draw_discovery",
        ],
    },
    Group {
        name: "network",
        what: "questions over a whole run: where a MAC or address is, paths, what if, intents, what is plugged in",
        words: &["path", "trace", "where is", "mac address", "plugged", "what if", "neighbor", "neighbour"],
        tools: &[
            "ask_network",
            "trace_path",
            "what_if",
            "intents",
            "get_topology",
            "get_discovery_results",
            "list_connected_devices",
            "export_connected_devices",
        ],
    },
    Group {
        name: "records",
        what: "investigations, past changes and checks, evidence by its handle, written reports",
        words: &["report", "incident", "investigation", "history", "evidence"],
        tools: &[
            "propose_investigation",
            "close_investigation",
            "history",
            "get_evidence",
            "write_report",
            "get_diagnosis",
        ],
    },
];

/// Said to a local model after the instructions every AI is given.
pub const PROMPT: &str = "\n\nYour tools: you are told about the everyday ones. The instructions above name others; \
they are in groups, and load_tools adds a group for the rest of the conversation. Call it when the work needs a tool \
you do not see, then call that tool. Never tell the engineer a tool is missing.\n\
A command a device refuses is not the end: read the device's words in the result, ask the device with the command cut \
short and ending in `?`, and send the form it takes; never the same line twice, at most three other forms, then say \
what you tried and what the device answered.";

fn in_a_group(tool: &str) -> bool {
    GROUPS.iter().any(|g| g.tools.contains(&tool))
}

/// Whether one of `words` stands in `text` as a word of its own.
fn names(text: &str, words: &[&str]) -> bool {
    let text = text.to_lowercase();
    words.iter().any(|w| {
        text.match_indices(w).any(|(at, _)| {
            let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
            edge(text[..at].chars().next_back()) && edge(text[at + w.len()..].chars().next())
        })
    })
}

/// The groups a conversation has open: those it asked for, those of a tool
/// it called and those the engineer's words name.
pub fn open_in(messages: &[Message]) -> BTreeSet<&'static str> {
    let mut open = BTreeSet::new();
    for m in messages {
        match m {
            Message::User { text } => {
                open.extend(
                    GROUPS
                        .iter()
                        .filter(|g| names(text, g.words))
                        .map(|g| g.name),
                );
            }
            Message::Assistant { calls, .. } => {
                for c in calls {
                    open.extend(opened_by(&c.name, &c.arguments));
                }
            }
            _ => {}
        }
    }
    open
}

/// The groups one call opens: the one it asks for, or, where the tool is
/// not of the short list, the first that has it.
fn opened_by(tool: &str, arguments: &Value) -> Option<&'static str> {
    if tool == LOAD {
        let asked = arguments["group"].as_str().unwrap_or_default().trim();
        return GROUPS
            .iter()
            .find(|g| g.name.eq_ignore_ascii_case(asked))
            .map(|g| g.name);
    }
    GROUPS
        .iter()
        .find(|g| g.tools.contains(&tool))
        .map(|g| g.name)
}

/// `all` cut to the short list, the open groups and [`LOAD`].
pub fn offered(all: &[ToolDef], open: &BTreeSet<&'static str>) -> Vec<ToolDef> {
    let mut out: Vec<ToolDef> = all
        .iter()
        .filter(|t| {
            !in_a_group(&t.name)
                || GROUPS
                    .iter()
                    .any(|g| open.contains(g.name) && g.tools.contains(&t.name.as_str()))
        })
        .cloned()
        .collect();
    let closed: Vec<&Group> = GROUPS.iter().filter(|g| !open.contains(g.name)).collect();
    if !closed.is_empty() {
        out.push(ToolDef {
            name: LOAD.into(),
            description: format!(
                "Adds a group of tools for the rest of the conversation. Groups: {}.",
                closed
                    .iter()
                    .map(|g| format!("{} ({})", g.name, g.what))
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            schema: json!({
                "type": "object",
                "properties": { "group": {
                    "type": "string",
                    "enum": closed.iter().map(|g| g.name).collect::<Vec<_>>()
                } },
                "required": ["group"],
                "additionalProperties": false
            }),
        });
    }
    out
}

/// What [`LOAD`] answers, and whether it is an error.
pub fn loaded(all: &[ToolDef], arguments: &Value) -> (String, bool) {
    let Some(group) = opened_by(LOAD, arguments).and_then(|n| GROUPS.iter().find(|g| g.name == n))
    else {
        let every: Vec<&str> = GROUPS.iter().map(|g| g.name).collect();
        return (
            format!(
                "There is no group called {}. The groups are: {}.",
                arguments["group"],
                every.join(", ")
            ),
            true,
        );
    };
    let tools: Vec<&str> = all
        .iter()
        .map(|t| t.name.as_str())
        .filter(|t| group.tools.contains(t))
        .collect();
    (
        format!("Loaded: {}. Call the one you need now.", tools.join(", ")),
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::super::chat::tool_defs_for;
    use super::super::provider::ToolCall;
    use super::*;

    fn asked(text: &str) -> Vec<Message> {
        vec![Message::User { text: text.into() }]
    }

    fn has(tools: &[ToolDef], name: &str) -> bool {
        tools.iter().any(|t| t.name == name)
    }

    #[test]
    fn every_tool_named_in_a_group_is_one_there_is_and_every_tool_can_be_reached() {
        let all = tool_defs_for(true);
        for g in GROUPS {
            for t in g.tools {
                assert!(has(&all, t), "{t} of {}", g.name);
            }
        }
        let every: BTreeSet<&'static str> = GROUPS.iter().map(|g| g.name).collect();
        let open = offered(&all, &every);
        assert_eq!(open.len(), all.len(), "with every group open, all of them");
        assert!(!has(&open, LOAD), "and nothing left to load");
    }

    /// The short list holds what following a document on a firewall and a
    /// Windows server takes, and is a fraction of the whole.
    #[test]
    fn the_short_list_does_the_everyday_work_and_is_short() {
        let all = tool_defs_for(true);
        let short = offered(
            &all,
            &open_in(&asked("Set up admin sign-in from my document")),
        );
        for t in [
            "list_devices",
            "run_show_command",
            "run_windows_read",
            "read_document",
            "get_runbook",
            "propose_config_change",
            "get_change_status",
            "run_diagnostic",
            LOAD,
        ] {
            assert!(has(&short, t), "{t}");
        }
        let size = |d: &[ToolDef]| {
            d.iter()
                .map(|t| t.name.len() + t.description.len() + t.schema.to_string().len())
                .sum::<usize>()
        };
        assert!(
            size(&short) * 2 < size(&all),
            "{} of {}",
            size(&short),
            size(&all)
        );
    }

    #[test]
    fn a_group_opens_when_it_is_asked_for_named_or_used() {
        assert!(open_in(&asked("why is the Meraki SSID down?")).contains("meraki"));
        assert!(
            open_in(&asked("otherwise raise the limit")).is_empty(),
            "ise is no word there"
        );
        let call = |name: &str, arguments: Value| Message::Assistant {
            text: String::new(),
            calls: vec![ToolCall {
                id: "1".into(),
                name: name.into(),
                arguments,
            }],
            native: None,
            provider: "local".into(),
        };
        assert!(open_in(&[call(LOAD, json!({ "group": "fmc" }))]).contains("fmc"));
        assert!(open_in(&[call("write_report", json!({}))]).contains("records"));
        assert!(open_in(&[call(LOAD, json!({ "group": "none" }))]).is_empty());
    }

    /// A tool an AI set to diagnose only is not given comes with no group.
    #[test]
    fn a_change_tool_is_not_loaded_for_an_ai_that_only_diagnoses() {
        let all = tool_defs_for(false);
        let open = offered(&all, &open_in(&asked("meraki")));
        assert!(has(&open, "meraki_uplinks") && !has(&open, "propose_api_change"));
        let (said, bad) = loaded(&all, &json!({ "group": "meraki" }));
        assert!(!bad && !said.contains("propose_api_change"), "{said}");
        assert!(loaded(&all, &json!({ "group": "x" })).1);
    }
}
