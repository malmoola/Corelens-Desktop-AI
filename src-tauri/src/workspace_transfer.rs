//! A project's workspace, as it travels in an export and as it is chosen
//! again where the project is brought in.
//!
//! An export — a `.corelens` file, a folder export, the copy written to the
//! shared folder — carries one small stamp beside the project: the name of
//! the workspace it came from and two switches, whether local only held
//! there and whether assistants could use it. Nothing else of the workspace
//! goes with it: no setting beyond those two, no folder, no key, no login.
//!
//! Where a project is brought in, nothing joins a workspace on its own: the
//! page proposes the workspace of the same name and asks, and the person
//! chooses. Joining never relaxes what the project came from: where it was
//! local only, the workspace it joins becomes local only; where assistants
//! were kept out, they are kept out of the workspace it joins. A stamp that
//! is absent (an export from before workspaces) holds nothing either way.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::{open_project, open_workspace, AppState};
use crate::vault_commands::db_err;
use crate::workspace_settings::{self, LOCAL_ONLY, MCP_ALLOWED};
use crate::workspaces::{self, UNASSIGNED};

/// The key of the stamp in a project's JSON, beside `meta` and `document`.
pub const STAMP_KEY: &str = "workspace";

/// What an export says of the workspace it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceStamp {
    /// The workspace's name; none for Unassigned, which is no customer's.
    pub name: Option<String>,
    /// Local only held for the project there: this computer's switch or
    /// the workspace's.
    pub local_only: bool,
    /// An assistant connected through the bridge could use the project
    /// there: the workspace allowed it and local only did not hold.
    pub assistants: bool,
}

/// The stamp of a stored project, as it stands now; none for a project
/// that is not stored.
pub fn stamp_of_project(
    conn: &Connection,
    project: &str,
) -> rusqlite::Result<Option<WorkspaceStamp>> {
    let Some(workspace) = workspaces::workspace_of(conn, project)? else {
        return Ok(None);
    };
    let name = if workspace == UNASSIGNED {
        None
    } else {
        workspaces::list(conn)?
            .workspaces
            .into_iter()
            .find(|w| w.id == workspace)
            .map(|w| w.name)
    };
    let local_only = crate::ai::local_only_in(conn, Some(&workspace)).on();
    let assistants =
        !local_only && workspace_settings::is_on(conn, &workspace, MCP_ALLOWED).unwrap_or(false);
    Ok(Some(WorkspaceStamp {
        name,
        local_only,
        assistants,
    }))
}

/// A project's JSON with the stamp put beside its `meta`, replacing any
/// stamp the text already carried; with none, without one.
pub fn stamped(json: &str, stamp: Option<&WorkspaceStamp>) -> Result<String, String> {
    let mut value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("That is not a Corelens project: {e}"))?;
    let object = value
        .as_object_mut()
        .ok_or("That is not a Corelens project.")?;
    match stamp {
        Some(stamp) => object.insert(
            STAMP_KEY.into(),
            serde_json::to_value(stamp).map_err(|e| e.to_string())?,
        ),
        None => object.remove(STAMP_KEY),
    };
    serde_json::to_string_pretty(&value).map_err(|e| e.to_string())
}

/// The stamp a project's JSON carries; none when it carries none, as an
/// export from before workspaces does.
///
/// Read leniently but never towards less: a switch that is present but
/// not `false` counts as on for local only and as off for assistants, and
/// a name is kept only when it is one a workspace could have.
pub fn read_stamp(value: &serde_json::Value) -> Option<WorkspaceStamp> {
    let stamp = value.get(STAMP_KEY)?;
    if !stamp.is_object() {
        // Something was written there; what it held cannot be told.
        return Some(WorkspaceStamp {
            name: None,
            local_only: true,
            assistants: false,
        });
    }
    let name = stamp
        .get("name")
        .and_then(|n| n.as_str())
        .map(str::trim)
        .filter(|n| !n.is_empty() && n.chars().count() <= 80 && !n.chars().any(char::is_control))
        .map(str::to_string);
    let local_only = stamp.get("localOnly").and_then(|v| v.as_bool()) != Some(false);
    let assistants = !local_only && stamp.get("assistants").and_then(|v| v.as_bool()) == Some(true);
    Some(WorkspaceStamp {
        name,
        local_only,
        assistants,
    })
}

/// The workspace of the same name, ignoring case and the space around it:
/// the one an import proposes. The page proposes it by the same rule
/// (`sameNamed`); this holds the rule for the tests here.
#[cfg(test)]
pub(crate) fn same_named(conn: &Connection, name: &str) -> rusqlite::Result<Option<String>> {
    let key = name.trim().to_lowercase();
    Ok(workspaces::list(conn)?
        .workspaces
        .into_iter()
        .find(|w| !w.unassigned && w.name.trim().to_lowercase() == key)
        .map(|w| w.id))
}

/// Where the person chose that a project brought in should go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A workspace that exists.
    Existing(String),
    /// A workspace to make, with this name.
    New(String),
}

impl Target {
    /// From the command's two arguments: exactly one of them.
    pub fn from_args(
        workspace_id: Option<String>,
        new_name: Option<String>,
    ) -> Result<Self, String> {
        let workspace_id = workspace_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let new_name = new_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        match (workspace_id, new_name) {
            (Some(id), None) => Ok(Target::Existing(id)),
            (None, Some(name)) => Ok(Target::New(name)),
            _ => Err(
                "Choose one workspace for the project: one that exists, or a new one with a name."
                    .into(),
            ),
        }
    }
}

/// What placing did, so the page can say it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Placed {
    pub workspace_id: String,
    /// The workspace was made for this.
    pub made: bool,
    /// Local only was turned on for it, as the project came from a
    /// workspace where it held.
    pub made_local_only: bool,
    /// Assistants were kept out of it, as the project came from a
    /// workspace that kept them out.
    pub kept_assistants_out: bool,
}

/// Makes ready the workspace a project brought in joins, as the person
/// chose it, so it holds at least what held where the project came from.
///
/// A new workspace is local only when the project's was and lets no
/// assistant in, as every new workspace starts. An existing one is made
/// local only where the project's was and it is not, and closed to
/// assistants where the project's was and it is open; it is never opened
/// up. With no stamp, nothing is changed.
pub fn place(
    conn: &Connection,
    target: &Target,
    from: Option<&WorkspaceStamp>,
) -> Result<Placed, String> {
    let tx = conn.unchecked_transaction().map_err(db_err)?;
    let (workspace_id, made) = match target {
        Target::Existing(id) => {
            if !workspaces::exists(&tx, id).map_err(db_err)? {
                return Err("That workspace no longer exists.".into());
            }
            (id.clone(), false)
        }
        Target::New(name) => (workspaces::create(&tx, name)?.id, true),
    };
    let mut placed = Placed {
        workspace_id: workspace_id.clone(),
        made,
        made_local_only: false,
        kept_assistants_out: false,
    };
    if let Some(from) = from {
        if from.local_only
            && !workspace_settings::is_on(&tx, &workspace_id, LOCAL_ONLY).map_err(db_err)?
        {
            workspace_settings::set(&tx, &workspace_id, LOCAL_ONLY, Some("1"))?;
            placed.made_local_only = true;
        }
        if !from.assistants
            && workspace_settings::is_on(&tx, &workspace_id, MCP_ALLOWED).map_err(db_err)?
        {
            workspace_settings::set(&tx, &workspace_id, MCP_ALLOWED, None)?;
            placed.kept_assistants_out = true;
        }
    }
    tx.commit().map_err(db_err)?;
    Ok(placed)
}

/// [`place`] for the page, held to the workspaces it may change: any on
/// the start screen, only the open project's while one is open.
pub fn place_for(
    state: &AppState,
    target: &Target,
    from: Option<&WorkspaceStamp>,
) -> Result<Placed, String> {
    if open_project(state).is_some() {
        match target {
            Target::Existing(id) if open_workspace(state).as_deref() == Some(id.as_str()) => {}
            _ => return Err(
                "Close the open project first: a project is brought in from the project screen."
                    .into(),
            ),
        }
    }
    let conn = state.db.lock().map_err(db_err)?;
    let placed = place(&conn, target, from)?;
    if placed.made_local_only || placed.kept_assistants_out {
        crate::applog::info(
            "workspaces",
            "an imported project made its workspace stricter",
        );
    }
    Ok(placed)
}

/// The stamp of a stored project, for the page to put in an export it
/// writes itself.
#[tauri::command(async)]
pub fn project_workspace_stamp(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<Option<WorkspaceStamp>, String> {
    let conn = state.db.lock().map_err(db_err)?;
    stamp_of_project(&conn, &project_id).map_err(db_err)
}

/// Makes ready the workspace a project from a file joins, once the person
/// has chosen it: an existing one (`workspace_id`) or a new one
/// (`new_name`). `from_local_only` and `from_assistants` are the file's
/// stamp, absent together where it carries none.
#[tauri::command(async)]
pub fn place_imported_project(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    workspace_id: Option<String>,
    new_name: Option<String>,
    from_local_only: Option<bool>,
    from_assistants: Option<bool>,
) -> Result<Placed, String> {
    crate::licence::permit(&state, crate::licence::Action::Edit)?;
    let target = Target::from_args(workspace_id, new_name)?;
    let from = match (from_local_only, from_assistants) {
        (None, None) => None,
        // Half a stamp is read towards the stricter side.
        (l, a) => Some(WorkspaceStamp {
            name: None,
            local_only: l.unwrap_or(true),
            assistants: a.unwrap_or(false) && l == Some(false),
        }),
    };
    let _switching = crate::mcp::local_only_switching();
    let before = crate::mcp::Scope::now(&state);
    let placed =
        crate::mcp::forward::saving_local_only(|| place_for(&state, &target, from.as_ref()))?;
    let after = crate::mcp::Scope::now(&state);
    crate::mcp::local_only_followed(&app, crate::mcp::Cause::Workspace, &before, &after);
    Ok(placed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        db::migrate_for_tests(&c);
        c
    }

    fn project(id: &str, updated: i64) -> String {
        format!(
            r#"{{"meta":{{"id":"{id}","name":"Example","customer":"","site":"","ticket":"","engineer":"","createdAt":1,"updatedAt":{updated},"archived":false}},"documentVersion":1,"document":{{"pages":[]}}}}"#
        )
    }

    fn save_into(conn: &Connection, id: &str, workspace: &str) {
        let meta = db::ProjectMeta {
            id: id.into(),
            name: "Example".into(),
            customer: String::new(),
            site: String::new(),
            ticket: String::new(),
            engineer: String::new(),
            description: String::new(),
            created_at: 1,
            updated_at: 5,
            archived: false,
        };
        let pkg = db::ProjectPackage {
            meta,
            document_version: 1,
            document: serde_json::json!({ "pages": [] }),
        };
        db::save_project_into(conn, &pkg, None, Some(workspace)).unwrap();
    }

    #[test]
    fn the_stamp_names_the_workspace_and_its_two_switches_and_nothing_else() {
        let conn = mem();
        let ws = workspaces::create(&conn, "Example Customer").unwrap();
        workspace_settings::set(&conn, &ws.id, LOCAL_ONLY, Some("1")).unwrap();
        workspace_settings::set(
            &conn,
            &ws.id,
            workspace_settings::LIBRARY_FOLDER,
            Some(std::env::temp_dir().to_str().unwrap()),
        )
        .unwrap();
        save_into(&conn, "p1", &ws.id);
        let stamp = stamp_of_project(&conn, "p1").unwrap().unwrap();
        assert_eq!(
            stamp,
            WorkspaceStamp {
                name: Some("Example Customer".into()),
                local_only: true,
                assistants: false
            }
        );
        let text = stamped(&project("p1", 5), Some(&stamp)).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let keys: Vec<&String> = value[STAMP_KEY].as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            ["assistants", "localOnly", "name"],
            "no folder, key or login of the workspace travels"
        );
        assert!(!text.contains(std::env::temp_dir().to_str().unwrap()));
        assert_eq!(read_stamp(&value), Some(stamp));
    }

    #[test]
    fn unassigned_travels_without_a_name_and_this_computers_local_only_counts() {
        let conn = mem();
        save_into(&conn, "p1", UNASSIGNED);
        assert_eq!(
            stamp_of_project(&conn, "p1").unwrap().unwrap(),
            WorkspaceStamp {
                name: None,
                local_only: false,
                assistants: false
            }
        );
        db::set_setting(&conn, "aiLocalOnly", Some("1")).unwrap();
        assert!(stamp_of_project(&conn, "p1").unwrap().unwrap().local_only);
        assert_eq!(stamp_of_project(&conn, "nobody").unwrap(), None);
    }

    #[test]
    fn assistants_travel_as_allowed_only_where_local_only_did_not_hold() {
        let conn = mem();
        let ws = workspaces::create(&conn, "Example Customer").unwrap();
        workspace_settings::set(&conn, &ws.id, MCP_ALLOWED, Some("1")).unwrap();
        save_into(&conn, "p1", &ws.id);
        assert!(stamp_of_project(&conn, "p1").unwrap().unwrap().assistants);
        workspace_settings::set(&conn, &ws.id, LOCAL_ONLY, Some("1")).unwrap();
        assert!(!stamp_of_project(&conn, "p1").unwrap().unwrap().assistants);
    }

    #[test]
    fn a_stamp_that_cannot_be_read_counts_as_the_stricter() {
        let v = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
        assert_eq!(
            read_stamp(&v(r#"{"meta":{}}"#)),
            None,
            "an export from before workspaces carries none"
        );
        assert_eq!(
            read_stamp(&v(r#"{"workspace":"x"}"#)),
            Some(WorkspaceStamp {
                name: None,
                local_only: true,
                assistants: false
            })
        );
        assert_eq!(
            read_stamp(&v(r#"{"workspace":{"name":"  A  "}}"#)),
            Some(WorkspaceStamp {
                name: Some("A".into()),
                local_only: true,
                assistants: false
            })
        );
        assert!(
            !read_stamp(&v(r#"{"workspace":{"localOnly":true,"assistants":true}}"#))
                .unwrap()
                .assistants
        );
        assert_eq!(
            read_stamp(&v(
                r#"{"workspace":{"name":"a\u0007b","localOnly":false,"assistants":"yes"}}"#
            )),
            Some(WorkspaceStamp {
                name: None,
                local_only: false,
                assistants: false
            })
        );
    }

    #[test]
    fn the_same_named_workspace_is_found_ignoring_case() {
        let conn = mem();
        let ws = workspaces::create(&conn, "Example Customer").unwrap();
        assert_eq!(
            same_named(&conn, " example customer ").unwrap(),
            Some(ws.id)
        );
        assert_eq!(same_named(&conn, "Other").unwrap(), None);
        assert_eq!(
            same_named(&conn, "Unassigned").unwrap(),
            None,
            "Unassigned is no customer's name"
        );
    }

    #[test]
    fn a_local_only_export_never_lands_as_not_local_only() {
        let conn = mem();
        let ws = workspaces::create(&conn, "Example Customer").unwrap();
        let from = WorkspaceStamp {
            name: Some("Example Customer".into()),
            local_only: true,
            assistants: false,
        };
        let placed = place(&conn, &Target::Existing(ws.id.clone()), Some(&from)).unwrap();
        assert!(placed.made_local_only);
        assert!(workspace_settings::is_on(&conn, &ws.id, LOCAL_ONLY).unwrap());
        // Into Unassigned as well.
        let placed = place(&conn, &Target::Existing(UNASSIGNED.into()), Some(&from)).unwrap();
        assert!(placed.made_local_only);
        assert!(workspace_settings::is_on(&conn, UNASSIGNED, LOCAL_ONLY).unwrap());
        // And a new workspace is made local only.
        let placed = place(&conn, &Target::New("Another Customer".into()), Some(&from)).unwrap();
        assert!(placed.made);
        assert!(workspace_settings::is_on(&conn, &placed.workspace_id, LOCAL_ONLY).unwrap());
        assert!(!workspace_settings::is_on(&conn, &placed.workspace_id, MCP_ALLOWED).unwrap());
    }

    #[test]
    fn assistants_are_kept_out_where_they_were_and_never_let_in() {
        let conn = mem();
        let open = workspaces::create(&conn, "Open Customer").unwrap();
        workspace_settings::set(&conn, &open.id, MCP_ALLOWED, Some("1")).unwrap();
        let kept_out = WorkspaceStamp {
            name: None,
            local_only: false,
            assistants: false,
        };
        let placed = place(&conn, &Target::Existing(open.id.clone()), Some(&kept_out)).unwrap();
        assert!(placed.kept_assistants_out && !placed.made_local_only);
        assert!(!workspace_settings::is_on(&conn, &open.id, MCP_ALLOWED).unwrap());

        // A project from a laxer workspace relaxes nothing.
        let closed = workspaces::create(&conn, "Closed Customer").unwrap();
        workspace_settings::set(&conn, &closed.id, LOCAL_ONLY, Some("1")).unwrap();
        let lax = WorkspaceStamp {
            name: None,
            local_only: false,
            assistants: true,
        };
        let placed = place(&conn, &Target::Existing(closed.id.clone()), Some(&lax)).unwrap();
        assert!(!placed.made_local_only && !placed.kept_assistants_out);
        assert!(workspace_settings::is_on(&conn, &closed.id, LOCAL_ONLY).unwrap());
        assert!(!workspace_settings::is_on(&conn, &closed.id, MCP_ALLOWED).unwrap());
    }

    #[test]
    fn an_export_from_before_workspaces_goes_where_it_is_put_and_changes_nothing() {
        let conn = mem();
        let open = workspaces::create(&conn, "Open Customer").unwrap();
        workspace_settings::set(&conn, &open.id, MCP_ALLOWED, Some("1")).unwrap();
        let placed = place(&conn, &Target::Existing(open.id.clone()), None).unwrap();
        assert_eq!(
            placed,
            Placed {
                workspace_id: open.id.clone(),
                made: false,
                made_local_only: false,
                kept_assistants_out: false
            }
        );
        assert!(workspace_settings::is_on(&conn, &open.id, MCP_ALLOWED).unwrap());
    }

    #[test]
    fn a_new_name_already_taken_or_a_workspace_gone_places_nothing() {
        let conn = mem();
        workspaces::create(&conn, "Example Customer").unwrap();
        let from = WorkspaceStamp {
            name: None,
            local_only: true,
            assistants: false,
        };
        assert!(place(&conn, &Target::New("example customer".into()), Some(&from)).is_err());
        assert!(place(&conn, &Target::Existing("gone".into()), Some(&from)).is_err());
        assert_eq!(workspaces::list(&conn).unwrap().workspaces.len(), 2);
        assert!(Target::from_args(None, None).is_err());
        assert!(Target::from_args(Some("a".into()), Some("b".into())).is_err());
        assert_eq!(
            Target::from_args(Some(" a ".into()), Some(" ".into())).unwrap(),
            Target::Existing("a".into())
        );
    }
}
