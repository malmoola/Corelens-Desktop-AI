//! A proposal as a document an administrator carries out by hand: the
//! title, the summary, the evidence, each setting before and after, the
//! steps in the vendor's own interface, the same change as API calls, how
//! to undo it, and a line saying Corelens did not apply it.
//!
//! Made from the record, whose bodies already passed the gate, and passed
//! through it again here: no key, token or password reaches the document.

use serde_json::Value;

use super::model::{ApiChange, Method};
use crate::mcp::redact;

/// One line of the document, whatever the proposer wrote: a line break or
/// markup in it would begin or hide a part of the document.
fn line(text: &str, secrets: &redact::Secrets) -> String {
    let clean = redact::gate(text, secrets).unwrap_or_else(|_| redact::MARK.to_string());
    crate::mcp::audit::one_line(&clean)
}

/// A table cell: one line, no pipe.
fn cell(text: &str, secrets: &redact::Secrets) -> String {
    line(text, secrets).replace('|', "/")
}

fn pretty(v: &Value, secrets: &redact::Secrets) -> String {
    serde_json::to_string_pretty(&super::sealed(v.clone(), secrets))
        .unwrap_or_default()
        .replace("```", "'''")
}

/// Where the vendor's interface is, as the document names it.
fn interface(c: &ApiChange) -> &'static str {
    match c.proposal.target {
        super::model::ApiTarget::Meraki => "the Meraki Dashboard",
        super::model::ApiTarget::Fmc => "the FMC",
        super::model::ApiTarget::Cdfmc => "the cloud-delivered FMC",
    }
}

/// The base every API path in the document is under.
fn base(c: &ApiChange) -> String {
    match c.proposal.target {
        super::model::ApiTarget::Meraki => "https://api.meraki.com/api/v1".into(),
        _ => format!(
            "https://{}/api/fmc_config/v1/domain/{{domainUUID}}",
            c.proposal.host.as_deref().unwrap_or("<FMC>")
        ),
    }
}

/// The proposal as Markdown.
pub fn markdown(project: &str, c: &ApiChange, secrets: &redact::Secrets) -> String {
    let p = &c.proposal;
    let s = secrets;
    let mut out = String::new();
    out.push_str(&format!("# {}\n\n", line(&p.title, s)));
    out.push_str(&format!(
        "Proposal {} for {} ({}), project {}. Proposed by {} on {}.\n\n",
        c.id,
        line(&p.touches.name, s),
        p.target.label(),
        line(project, s),
        line(&c.proposer, s),
        crate::mcp::audit_time(c.created_ms),
    ));
    out.push_str(&format!(
        "**Not applied by Corelens.** This document was downloaded so that an administrator can make the change by hand. Corelens sent nothing to {} for it when it was downloaded.\n\n",
        interface(c)
    ));

    out.push_str("## Summary\n\n");
    out.push_str(&format!("{}\n\n", line(&p.why, s)));
    let t = &p.touches;
    for (label, v) in [
        ("Organization", &t.organization),
        ("Network", &t.network),
        ("Device", &t.device),
        ("Object", &t.object),
    ] {
        if let Some(v) = v.as_deref().filter(|v| !v.is_empty()) {
            out.push_str(&format!("- {label}: {}\n", line(v, s)));
        }
    }
    if let Some(h) = p.host.as_deref() {
        out.push_str(&format!("- Management host: {}\n", line(h, s)));
    }
    out.push('\n');

    if !p.evidence.is_empty() {
        out.push_str("## Evidence\n\n");
        for e in &p.evidence {
            out.push_str(&format!("- {}\n", line(e, s)));
        }
        out.push('\n');
    }

    out.push_str("## Risk and what it reaches\n\n");
    out.push_str(&format!(
        "- Risk: {}\n- Reaches: {}\n\n",
        if p.risk.is_empty() {
            "not stated".into()
        } else {
            line(&p.risk, s)
        },
        if p.blast_radius.is_empty() {
            "not stated".into()
        } else {
            line(&p.blast_radius, s)
        },
    ));

    if !p.settings.is_empty() {
        out.push_str(
            "## Settings, before and after\n\n| Setting | Before | After |\n|---|---|---|\n",
        );
        for st in &p.settings {
            out.push_str(&format!(
                "| {} | {} | {} |\n",
                cell(&st.name, s),
                cell(&st.before, s),
                cell(&st.after, s)
            ));
        }
        out.push('\n');
    }

    out.push_str(&format!("## Steps in {}\n\n", interface(c)));
    if p.manual_steps.is_empty() {
        out.push_str("The proposer wrote no steps for the vendor's interface; the API calls below say what changes.\n\n");
    } else {
        for (i, m) in p.manual_steps.iter().enumerate() {
            out.push_str(&format!("{}. {}\n", i + 1, line(m, s)));
        }
        out.push('\n');
    }

    if p.target.deploys() {
        out.push_str("## Deployment\n\n");
        if p.deploy_to.is_empty() {
            out.push_str(
                "Deploy the change from Deploy > Deployment to the devices it reaches.\n\n",
            );
        } else {
            out.push_str("Deploy the change from Deploy > Deployment to:\n\n");
            for d in &p.deploy_to {
                out.push_str(&format!("- {} ({})\n", line(&d.name, s), line(&d.id, s)));
            }
            out.push('\n');
        }
    }

    out.push_str("## The same change through the API\n\n");
    out.push_str(&format!(
        "Each path is under `{}`. The key or token goes in a header and is not written here.\n\n",
        base(c)
    ));
    for (i, st) in p.steps.iter().enumerate() {
        out.push_str(&format!(
            "{}. `{} {}`{}\n",
            i + 1,
            st.method.as_str(),
            line(&st.path, s),
            if st.what.is_empty() {
                String::new()
            } else {
                format!(": {}", line(&st.what, s))
            }
        ));
        if let Some(r) = st.read_path() {
            out.push_str(&format!("   Read first, and keep: `GET {}`\n", line(r, s)));
        }
        if let (Some(b), false) = (&st.body, st.method == Method::Delete) {
            out.push_str(&format!("\n```json\n{}\n```\n", pretty(b, s)));
        }
        out.push('\n');
    }
    if p.target.deploys() {
        out.push_str("Then `POST /deployment/deploymentrequests` for the devices above, and follow `GET /job/taskstatuses/{taskId}` until it ends.\n\n");
    }

    if !p.expect.is_empty() {
        out.push_str("## Check afterwards\n\n");
        for e in &p.expect {
            out.push_str(&format!(
                "- `GET {}`{} is `{}`\n",
                line(&e.path, s),
                if e.pointer.is_empty() {
                    String::new()
                } else {
                    format!(" at `{}`", line(&e.pointer, s))
                },
                line(&e.value.to_string(), s)
            ));
        }
        out.push('\n');
    }

    out.push_str("## How to undo it\n\n");
    if p.undo_steps.is_empty() {
        out.push_str(&format!(
            "Set each setting above back to its Before value in {}.\n",
            interface(c)
        ));
    } else {
        for (i, u) in p.undo_steps.iter().enumerate() {
            out.push_str(&format!("{}. {}\n", i + 1, line(u, s)));
        }
    }
    out.push_str("\nThrough the API, in reverse order: a PUT is undone by a PUT of the state read before it, a POST by a DELETE of what it created, a DELETE by a POST of the state read before it");
    out.push_str(if p.target.deploys() {
        ", then a deployment again.\n\n"
    } else {
        ".\n\n"
    });
    if !c.rollback_limits.is_empty() {
        out.push_str("### What a rollback cannot put back\n\n");
        for l in &c.rollback_limits {
            out.push_str(&format!("- {}\n", line(l, s)));
        }
        out.push('\n');
    }

    out.push_str(&format!(
        "---\n\nWritten by Corelens Desktop AI on {}. This proposal was not applied by Corelens; it remains open in Corelens until it is approved there or denied.\n",
        crate::mcp::audit_time(now_ms())
    ));
    out
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
