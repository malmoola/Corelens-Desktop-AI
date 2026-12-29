//! Documents written for other readers (a manual, a reference file made by
//! an AI, a page saved from a wiki), read as what they are: their tasks,
//! the steps under each, what to do when one fails, and how to go back.
//! Every document here is made up.

use super::extract::{from_bytes, Block};
use super::runbook::{self, Runbook};
use super::search::{sections, SECTION_CHARS};

fn md(src: &str) -> Vec<Block> {
    from_bytes("md", src.as_bytes()).unwrap()
}

fn book(src: &str) -> Runbook {
    runbook::read(&md(src), "file").expect("a runbook")
}

fn ids(p: &runbook::Part) -> Vec<&str> {
    p.steps.iter().map(|s| s.id.as_str()).collect()
}

const MANUAL: &str = "---
title: Example sign-in
secrets: none
---

# How to use this file

Read the part you need. 1. is not a step here.

# Part 1. The record

- Name `EDGE-1`.

# Part 3. Procedures

## Procedure: Sign-in: The values used

| What | Value |
|---|---|
| Server | `dir1.example.net` |

## Procedure: Sign-in: Part B. The firewall

Done as a superuser.

### Task step 5. Save a snapshot first

**Where:** Device > Setup.

**Check:** the snapshot is listed.

### Task step 6. Server profile

1. Open the page.
2. Fill it in.

```
set shared example one

set shared example two
```

## Procedure: Sign-in: Part C. Prove it

### Task step 7. Sign in

```
show clock
```

## Procedure: Sign-in: If it does not work

| What you see | What to do |
|---|---|
| Server is down | Step 6 |

## Procedure: Sign-in: Going back

1. Load the snapshot.
2. Commit.

## Procedure: Certificate: Part A. The request

### Task step 1. Make the request

Made on the firewall.

### Task step 2. Export it

Saved as a file.

# Part 4. What was learned

1. Check the route first.
2. Check the name.
";

#[test]
fn steps_written_as_headings_are_the_steps_and_what_is_numbered_inside_one_is_not() {
    let rb = book(MANUAL);
    assert_eq!(
        rb.parts
            .iter()
            .map(|p| p.title.as_str())
            .collect::<Vec<_>>(),
        [
            "Procedure: Sign-in: Part B. The firewall",
            "Procedure: Sign-in: Part C. Prove it",
            "Procedure: Certificate: Part A. The request",
        ]
    );
    let b = &rb.parts[0];
    assert_eq!(ids(b), ["5", "6"]);
    assert_eq!(b.steps[0].title, "Save a snapshot first");
    assert_eq!(b.steps[1].notes, ["1. Open the page.", "2. Fill it in."]);
    assert_eq!(
        b.steps[1].commands[0].lines,
        ["set shared example one", "set shared example two"]
    );
    assert_eq!(rb.parts[1].steps[0].kind(), "check");
}

#[test]
fn a_procedure_keeps_its_values_its_troubleshooting_and_its_way_back() {
    let rb = book(MANUAL);
    for p in &rb.parts[..2] {
        assert!(
            p.intro.iter().any(|l| l.contains("dir1.example.net")),
            "{}",
            p.title
        );
        assert!(
            p.trouble.iter().any(|l| l.contains("Server is down")),
            "{}",
            p.title
        );
        assert_eq!(p.rollback, ["1. Load the snapshot.", "2. Commit."]);
    }
    let other = &rb.parts[2];
    assert!(other.trouble.is_empty() && other.rollback.is_empty());
    assert!(!other.intro.iter().any(|l| l.contains("dir1.example.net")));
}

#[test]
fn a_part_of_a_manual_is_found_by_the_words_a_person_uses() {
    let rb = book(MANUAL);
    assert_eq!(rb.find("sign-in firewall").unwrap().steps[0].id, "5");
    assert_eq!(rb.find("certificate").unwrap().steps[0].id, "1");
}

#[test]
fn tasks_without_numbered_steps_are_parts_with_a_step_for_each_command_block() {
    let rb = book(
        "# Facts\n\nThe domain is example.net.\n\n\
         # Task: make the group\n\nFor: sign-in.\n\nRun this on the server:\n\n```\nNew-Example -Name Admins\n```\n\n\
         Check it:\n\n```\nGet-Example Admins\n```\n\n\
         # Task: add the client\n\n| Field | Value |\n|---|---|\n| Name | fw |\n\n\
         # Lessons\n\n- Use names.\n",
    );
    assert_eq!(
        rb.parts
            .iter()
            .map(|p| p.title.as_str())
            .collect::<Vec<_>>(),
        ["Task: make the group", "Task: add the client"]
    );
    assert_eq!(ids(&rb.parts[0]), ["1", "2"]);
    let client = &rb.parts[1].steps;
    assert_eq!(client.len(), 1);
    assert_eq!(client[0].kind(), "manual");
    assert!(client[0].notes.iter().any(|l| l.contains("Name | fw")));
}

#[test]
fn a_plain_numbered_procedure_under_its_own_headings_is_a_runbook() {
    let rb = book(
        "# Replace a switch\n\n## Prerequisites\n\nA spare.\n\n## Procedure\n\n1. SW-1:\n\n```\nshow version\n```\n\n2. Swap it.\n\n## Troubleshooting\n\nNo link: change the cable.\n\n## Rollback\n\nPut the old one back.\n",
    );
    assert_eq!(rb.title, "Replace a switch");
    assert_eq!(rb.parts.len(), 1);
    let p = &rb.parts[0];
    assert_eq!(ids(p), ["1", "2"]);
    assert_eq!(p.steps[0].devices, ["SW-1"]);
    assert_eq!(p.trouble, ["No link: change the cable."]);
    assert_eq!(p.rollback, ["Put the old one back."]);
}

#[test]
fn a_reference_file_with_no_tasks_is_still_not_a_runbook() {
    let src = "# Design\n\nThe core is a pair.\n\n## Addresses\n\n1. The first block is for servers.\n2. The second is for users.\n";
    assert!(runbook::read(&md(src), "x").is_none());
}

#[test]
fn front_matter_quotes_and_underlined_headings_are_read_for_what_they_say() {
    let b = md("---\ntitle: Example\nlab: made up\n---\n\nMain title\n==========\n\nSecond\n---\n\n> A note\n> on two lines.\n");
    assert_eq!(
        b,
        [
            Block::Para {
                text: "title: Example".into(),
                mono: false
            },
            Block::Para {
                text: "lab: made up".into(),
                mono: false
            },
            Block::Heading {
                level: 1,
                text: "Main title".into()
            },
            Block::Heading {
                level: 2,
                text: "Second".into()
            },
            Block::Para {
                text: "A note on two lines.".into(),
                mono: false
            },
        ]
    );
}

#[test]
fn an_indented_list_item_is_text_and_a_fence_inside_a_list_is_commands() {
    let b = md("- Settings:\n    - Vendor code 25\n    - Value one\n\n1. Run:\n\n    ```\n    show clock\n      inner\n    ```\n");
    let mono: Vec<&str> = b
        .iter()
        .filter_map(|b| match b {
            Block::Para { text, mono: true } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(mono, ["show clock", "  inner"]);
}

#[test]
fn a_table_without_outer_bars_is_a_table_and_one_line_with_a_bar_is_not() {
    let b = md("Field | Value\n--- | ---\nName | fw\n\nshow run | include ntp\n");
    assert_eq!(
        b,
        [
            Block::Table {
                rows: vec![
                    vec!["Field".into(), "Value".into()],
                    vec!["Name".into(), "fw".into()]
                ]
            },
            Block::Para {
                text: "show run | include ntp".into(),
                mono: false
            },
        ]
    );
}

#[test]
fn a_file_saved_as_utf_16_reads_the_same() {
    let src = "# Título\n\ntexto\n";
    let mut le = vec![0xff, 0xfe];
    le.extend(src.encode_utf16().flat_map(u16::to_le_bytes));
    let mut be = vec![0xfe, 0xff];
    be.extend(src.encode_utf16().flat_map(u16::to_be_bytes));
    assert_eq!(from_bytes("md", &le).unwrap(), md(src));
    assert_eq!(from_bytes("md", &be).unwrap(), md(src));
    assert_eq!(
        from_bytes("md", format!("\u{feff}{src}").as_bytes()).unwrap(),
        md(src)
    );
}

#[test]
fn a_long_table_is_cut_between_rows_and_each_piece_keeps_its_header() {
    let mut src = String::from("# Ports\n\n| Port | Use |\n|---|---|\n");
    for i in 0..200 {
        src.push_str(&format!(
            "| Ethernet1/{i} | link number {i} to somewhere |\n"
        ));
    }
    let s = sections(&md(&src));
    assert!(s.len() > 3);
    for piece in &s {
        assert!(
            piece.text.len() <= SECTION_CHARS + 200,
            "{}",
            piece.text.len()
        );
        assert!(piece.text.starts_with("| Port | Use |"), "{}", piece.text);
    }
    assert!(s.last().unwrap().text.contains("Ethernet1/199"));
}

#[test]
fn a_web_page_a_sheet_of_values_and_a_data_file_are_read() {
    let html = "<html><head><title>x</title><style>p{}</style></head><body><h1>Task: sign &amp; import</h1><p>First<br>then.</p><ol><li>Make it.</li><li>Send it.</li></ol><pre>show clock\nshow version</pre><table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table><script>no()</script></body></html>";
    let b = from_bytes("html", html.as_bytes()).unwrap();
    assert_eq!(
        b[0],
        Block::Heading {
            level: 1,
            text: "Task: sign & import".into()
        }
    );
    assert!(b.contains(&Block::Para {
        text: "1. Make it.".into(),
        mono: false
    }));
    assert!(b.contains(&Block::Para {
        text: "show version".into(),
        mono: true
    }));
    assert!(b.contains(&Block::Table {
        rows: vec![vec!["A".into(), "B".into()], vec!["1".into(), "2".into()]]
    }));
    assert!(!format!("{b:?}").contains("no()"));

    let csv = from_bytes("csv", b"name,use\n\"a, b\",\"say \"\"hi\"\"\"\n").unwrap();
    assert_eq!(
        csv,
        [Block::Table {
            rows: vec![
                vec!["name".into(), "use".into()],
                vec!["a, b".into(), "say \"hi\"".into()]
            ]
        }]
    );
    let yaml = from_bytes("yaml", b"site: one\nvlans:\n  - 10\n").unwrap();
    assert_eq!(
        yaml[2],
        Block::Para {
            text: "  - 10".into(),
            mono: true
        }
    );
}

#[test]
fn what_undoes_a_step_is_never_one_of_the_commands_it_runs() {
    let rb = book(
        "# Procedure: Group\n\n## Step 1. SRV-1 – Make it\n\n```\nNew-Example A\n```\n\n**Undo:** switch it off.\n\n```\nDisable-Example A\n```\n\n**Check:** it is listed.\n\n```\nshow clock\n```\n\n## Step 2. SRV-1 – Next\n\nDone by hand.\n",
    );
    let s = &rb.parts[0].steps[0];
    assert_eq!(s.devices, ["SRV-1"]);
    let run: Vec<&str> = s
        .commands
        .iter()
        .flat_map(|c| c.lines.iter().map(String::as_str))
        .collect();
    assert_eq!(run, ["New-Example A", "show clock"]);
    assert!(s.notes.iter().any(|n| n.trim() == "Disable-Example A"));
}
