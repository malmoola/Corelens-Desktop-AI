//! Which PowerShell only reads.
//!
//! A read is one pipeline of commands on a short list, written plainly.
//! What decides is where a command can start: at the beginning, after a
//! bar, and inside round or curly brackets. At each of those stands a
//! listed command, or the value being worked on (`$_`, a text, a number),
//! or the line is not a read. Whatever could make something else run (a
//! method's call, a type, a variable, an assignment, a call operator, a
//! redirection, a value computed inside a text) is not taken at all, so
//! nothing has to be guessed about it. A line that is no read is not
//! wrong: it is proposed to the engineer instead.

/// Cmdlets that only read, whole names, lower case.
const CMDLETS: &[&str] = &[
    "get-acl",
    "get-certificationauthority",
    "get-cimclass",
    "get-ciminstance",
    "get-command",
    "get-computerinfo",
    "get-date",
    "get-eventlog",
    "get-gpinheritance",
    "get-content",
    "get-gpo",
    "get-gpregistryvalue",
    "get-gppermission",
    "get-hotfix",
    "get-localgroup",
    "get-localgroupmember",
    "get-localuser",
    "get-module",
    "get-npsradiusclient",
    "get-process",
    "get-scheduledtask",
    "get-service",
    "get-smbshare",
    "get-timezone",
    "get-uptime",
    "get-windowsfeature",
    "get-winevent",
    "resolve-dnsname",
    "test-connection",
    "test-netconnection",
    "test-path",
];

/// Families of cmdlets that only read, by how their names begin.
const FAMILIES: &[&str] = &["get-ad", "get-ca", "get-dhcpserver", "get-dns", "get-net"];

/// In those families, what gives a secret away or does more than read,
/// by how its name begins: replication and the directory's database hold
/// password hashes, a key credential is one, and Get-NetView collects a
/// bundle of files on the server.
const NOT_READ: &[&str] = &[
    "get-adrepl",
    "get-addb",
    "get-adkeycredential",
    "get-adserviceaccountpassword",
    "get-cabackup",
    "get-netview",
];

/// Classes that do something when they are read: listing installed
/// products makes Windows check and repair each one.
const NOT_READ_CLASSES: &[&str] = &["win32_product"];

/// Cmdlets that shape what came before them.
const SHAPES: &[&str] = &[
    "convertto-json",
    "foreach-object",
    "format-list",
    "format-table",
    "group-object",
    "measure-object",
    "out-string",
    "select-object",
    "select-string",
    "sort-object",
    "where-object",
];

/// Short names people type for them.
const ALIASES: &[(&str, &str)] = &[
    ("?", "where-object"),
    ("where", "where-object"),
    ("%", "foreach-object"),
    ("foreach", "foreach-object"),
    ("select", "select-object"),
    ("sort", "sort-object"),
    ("measure", "measure-object"),
    ("ft", "format-table"),
    ("fl", "format-list"),
    ("tnc", "test-netconnection"),
    ("gcim", "get-ciminstance"),
];

/// Programs, each with how it is read with here, which is all of what it
/// is taken with: every argument is on a list ([`program`]).
const PROGRAMS: &[(&str, &str)] = &[
    ("hostname", "hostname"),
    ("whoami", "whoami, whoami /all, /groups, /user or /upn"),
    ("ipconfig", "ipconfig, ipconfig /all"),
    (
        "certutil",
        "certutil -dump or -verify with one certificate or request named in full (C:\\pki\\name.cer), -store with a store's name and a certificate's, -catemplates, -cainfo, -getreg with a name, -view with -out and column names; and -config SERVER\\CA, -v, -enterprise, -user, -silent",
    ),
    (
        "netsh",
        "netsh nps show np, crp or registeredserver; netsh interface show interface; netsh advfirewall show allprofiles, currentprofile, domainprofile, privateprofile, publicprofile or global",
    ),
    (
        "w32tm",
        "w32tm /query with /status, /source, /peers or /configuration, and /verbose",
    ),
    (
        "nltest",
        "nltest /dsgetdc:DOMAIN or /sc_query:DOMAIN; the domain's controllers are listed by Get-ADDomainController -Filter *",
    ),
    ("gpresult", "gpresult /r, gpresult /r /scope computer or user"),
    (
        "auditpol",
        "auditpol /get /category:* or /category:NAME, /subcategory:NAME",
    ),
    ("repadmin", "repadmin /showrepl, repadmin /replsummary"),
];

/// Names that hold a secret, wherever they stand in a line: not asked for,
/// and not shown where an answer holds one.
const SECRET_NAMES: &[&str] = &[
    "sharedsecret",
    "admpwd",
    "mslaps-",
    "unicodepwd",
    "managedpassword",
    "recoverypassword",
    "keypackage",
    "userpassword",
    "unixuserpassword",
    "mssfu30password",
];

/// What can follow a text a block compares.
const COMPARES: &[&str] = &[
    "-eq",
    "-ne",
    "-gt",
    "-ge",
    "-lt",
    "-le",
    "-like",
    "-notlike",
    "-match",
    "-notmatch",
    "-in",
    "-notin",
    "-contains",
    "-notcontains",
];

const LONGEST: usize = 2_000;

#[derive(Debug, Clone, PartialEq)]
enum Token {
    /// A word as typed, outside any quotes.
    Word(String),
    /// A quoted text.
    Text(String),
    Bar,
    Open,
    Close,
    BlockOpen,
    BlockClose,
}

const JOINED: &str =
    "a quote or a bracket touches the word beside it, which PowerShell reads as one: put a space between them, or write the word without quotes";

fn tokens(line: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    // Whether the last character was part of a word, a text or a closing
    // bracket: a round bracket right after one calls a method.
    let mut touching = false;
    while let Some(c) = chars.next() {
        let was_touching = std::mem::replace(&mut touching, false);
        match c {
            ' ' => {}
            '|' => {
                if chars.peek() == Some(&'|') {
                    return Err("it joins two commands with `||`".into());
                }
                out.push(Token::Bar);
            }
            '(' => {
                if was_touching {
                    return Err("it calls a method, which can do more than read".into());
                }
                out.push(Token::Open);
            }
            ')' => {
                out.push(Token::Close);
                touching = true;
            }
            '{' => out.push(Token::BlockOpen),
            '}' => {
                out.push(Token::BlockClose);
                touching = true;
            }
            '\'' | '"' => {
                // PowerShell joins a text to what it touches: `Get-X'y'` is
                // the one name `Get-Xy`. Only a list's comma and the colon of
                // a parameter (`-Name:'x'`) keep the two apart.
                let apart = match out.last() {
                    Some(Token::Word(w)) => {
                        w.ends_with(',') || (w.starts_with('-') && w.ends_with(':'))
                    }
                    _ => false,
                };
                if was_touching && !apart {
                    return Err(JOINED.into());
                }
                let mut t = String::new();
                loop {
                    match chars.next() {
                        None => return Err("a quote in it is not closed".into()),
                        Some(q) if q == c => {
                            if chars.peek() != Some(&c) {
                                break;
                            }
                            chars.next();
                            t.push(c);
                        }
                        Some('$') if c == '"' => {
                            return Err("it computes a value inside a text in double quotes: use single quotes".into());
                        }
                        Some(x) => t.push(x),
                    }
                }
                out.push(Token::Text(t));
                touching = true;
            }
            ';' => {
                return Err("it holds more than one command: give each as a call of its own".into())
            }
            '&' => return Err("it uses the call operator `&`".into()),
            '<' | '>' => return Err("it redirects its output or input".into()),
            '[' | ']' => return Err("it uses a type or an index in square brackets".into()),
            '=' => return Err("it assigns a value".into()),
            '@' => return Err("it uses `@`, which builds or spreads a value".into()),
            '#' => return Err("it holds a comment".into()),
            c => {
                // The same the other way round; a list goes on with a comma,
                // and a bracket's value is asked for a property with a dot.
                let goes_on = c == ',' || (c == '.' && !matches!(out.last(), Some(Token::Text(_))));
                if was_touching && !goes_on {
                    return Err(JOINED.into());
                }
                let mut w = String::from(c);
                while let Some(n) = chars.peek() {
                    if " |(){}'\";&<>[]=@#".contains(*n) {
                        break;
                    }
                    w.push(*n);
                    chars.next();
                }
                check_word(&w)?;
                out.push(Token::Word(w));
                touching = true;
            }
        }
    }
    Ok(out)
}

/// A word holding a variable holds only the value being worked on, or one
/// of the three constants.
fn check_word(w: &str) -> Result<(), String> {
    if w == "--%" {
        return Err("it turns off how PowerShell reads the line (`--%`)".into());
    }
    if w.contains("::") {
        return Err("it uses a type's own member (`::`)".into());
    }
    // The object's own view of itself lists every property without a name.
    if w.to_ascii_lowercase().contains(".ps") && !w.to_ascii_lowercase().contains(".psc") {
        return Err("it lists an object's properties without naming them".into());
    }
    let Some(at) = w.find('$') else {
        return Ok(());
    };
    let v = w[at..].to_ascii_lowercase();
    let plain = |s: &str| {
        s.split('.')
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
    };
    let v = v.trim_end_matches(',');
    let known = matches!(v, "$_" | "$true" | "$false" | "$null")
        || v.strip_prefix("$_.").is_some_and(plain);
    // `-Confirm:$false` and the like.
    let switch = at == 0 || (w.starts_with('-') && w[..at].ends_with(':'));
    if known && switch {
        Ok(())
    } else {
        Err(format!("it uses a variable (`{w}`)"))
    }
}

/// What a command position holds, checked.
fn starts_plainly(t: &Token) -> bool {
    match t {
        Token::Text(_) => true,
        Token::Word(w) => {
            let l = w.to_ascii_lowercase();
            l.starts_with("$_")
                || matches!(l.as_str(), "$true" | "$false" | "$null" | "-not" | "!")
                || l.chars().all(|c| c.is_ascii_digit())
        }
        _ => false,
    }
}

/// Whether a name is a cmdlet's and nothing else: letters and digits
/// around one hyphen. A name with a path, a dot or a colon in it is a
/// file or a drive, whatever it begins with.
fn verb_noun(name: &str) -> bool {
    let plain = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric());
    name.split_once('-')
        .is_some_and(|(verb, noun)| plain(verb) && plain(noun))
}

fn is_cmdlet(name: &str) -> bool {
    verb_noun(name)
        && (CMDLETS.contains(&name)
            || SHAPES.contains(&name)
            || (FAMILIES.iter().any(|f| name.starts_with(f))
                && !NOT_READ.iter().any(|n| name.starts_with(n))))
}

/// Whether a program is only reading with these arguments, which are all
/// of them, in lower case. Nothing may follow what is listed: a second
/// verb after a read is still a verb.
fn program(name: &str, w: &[&str]) -> bool {
    let named = |word: &str, verbs: &[&str]| {
        word.split_once(':').is_some_and(|(verb, name)| {
            verbs.contains(&verb)
                && !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        })
    };
    match name {
        "hostname" => w.is_empty(),
        "whoami" => matches!(w, [] | ["/all" | "/groups" | "/user" | "/upn"]),
        "ipconfig" => matches!(w, [] | ["/all"]),
        "w32tm" => matches!(
            w,
            [
                "/query",
                "/status" | "/source" | "/peers" | "/configuration"
            ] | [
                "/query",
                "/status" | "/source" | "/peers" | "/configuration",
                "/verbose"
            ]
        ),
        "nltest" => matches!(w, [one] if named(one, &["/dsgetdc", "/sc_query"])),
        "gpresult" => matches!(w, ["/r"] | ["/r", "/scope", "computer" | "user"]),
        "auditpol" => matches!(
            w,
            ["/get", what] if *what == "/category:*" || named(what, &["/category", "/subcategory"])
        ),
        "repadmin" => matches!(w, ["/showrepl"] | ["/replsummary"]),
        "netsh" => matches!(
            w,
            ["nps", "show", "np" | "crp" | "registeredserver"]
                | ["interface", "show", "interface"]
                | [
                    "advfirewall",
                    "show",
                    "allprofiles"
                        | "currentprofile"
                        | "domainprofile"
                        | "privateprofile"
                        | "publicprofile"
                        | "global"
                ]
        ),
        "certutil" => certutil(w).is_ok(),
        _ => false,
    }
}

/// certutil's reads: one verb, the options that only say where to look,
/// and after the verb what that verb reads. A file is a certificate or a
/// request named in full ([`public_file`]).
fn certutil(w: &[&str]) -> Result<(), String> {
    let of = |word: &str, more: &[char]| {
        !word.is_empty()
            && word
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || more.contains(&c))
    };
    let (mut verb, mut out, mut rest) = (None, false, Vec::new());
    let mut words = w.iter();
    while let Some(word) = words.next() {
        match *word {
            "-v" | "-silent" | "-enterprise" | "-user" => {}
            "-config" => match words.next() {
                Some(&"-") => return Err("`-config -` opens a window that nobody can answer: name the CA as -config SERVER\\CA".into()),
                Some(ca) if of(ca, &['.', '-', '_', '\\']) && !ca.starts_with('-') => {}
                _ => return Err("-config is followed by the CA as SERVER\\CA, without quotes".into()),
            },
            "-out" => match words.next() {
                Some(columns) if of(columns, &[',', '.']) => out = true,
                _ => return Err("-out is followed by column names with commas between them and no spaces".into()),
            },
            "-dump" | "-store" | "-verify" | "-catemplates" | "-cainfo" | "-getreg" | "-view" => {
                if verb.replace(*word).is_some() {
                    return Err("it gives certutil more than one verb".into());
                }
            }
            option if option.starts_with(['-', '/']) => {
                return Err("it gives certutil an option Corelens does not know as a read".into())
            }
            plain => rest.push(plain),
        }
    }
    let Some(verb) = verb else {
        return Err("it gives certutil no verb Corelens knows as a read".into());
    };
    if out && verb != "-view" {
        return Err("-out goes with -view".into());
    }
    let fits = match verb {
        "-dump" | "-verify" => matches!(rest.as_slice(), [file] if public_file(file)),
        // `-store NAME ID FILE` writes the certificate to FILE.
        "-store" => rest.len() <= 2 && rest.iter().all(|r| of(r, &[])),
        "-cainfo" => rest.len() <= 1 && rest.iter().all(|r| of(r, &[])),
        "-getreg" => rest.len() <= 1 && rest.iter().all(|r| of(r, &['\\', '.', '_', '-'])),
        "-view" => matches!(
            rest.as_slice(),
            [] | ["log" | "queue" | "revoked" | "ext" | "attrib" | "crl"]
        ),
        _ => rest.is_empty(),
    };
    if fits {
        Ok(())
    } else {
        Err(match verb {
            "-dump" | "-verify" => format!("certutil {verb} is taken with one certificate or request, named in full on the server's own disk and without quotes (C:\\pki\\name.cer; .cer, .crt, .csr, .req)"),
            "-store" => "certutil -store is taken with a store's name and one certificate's: with a third name it writes a file".into(),
            _ => format!("what follows certutil {verb} is not something Corelens knows as a read"),
        })
    }
}

/// One command with its arguments, up to the bar or bracket that ends it.
/// Whether it names one certificate or request on the server's own disk:
/// PowerShell reads a comma as a second file, `$` as a variable, brackets as
/// a pattern, a second colon as another stream, and `\\\\` as another
/// computer.
fn public_file(file: &str) -> bool {
    let low = file.to_ascii_lowercase();
    let b = low.as_bytes();
    b.len() > 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && matches!(b[2], b'\\' | b'/')
        && b[3..].iter().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, b'\\' | b'/' | b'.' | b'-' | b'_' | b' ')
        })
        && [".cer", ".crt", ".csr", ".req"]
            .iter()
            .any(|e| low.ends_with(e))
}

/// `piped`: whether the command stands right after a bar.
fn check_command(name: &str, args: &[&Token], piped: bool) -> Result<(), String> {
    let words: Vec<String> = args
        .iter()
        .filter_map(|t| match t {
            Token::Word(w) => Some(w.to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    if let Some((base, reads)) = PROGRAMS
        .iter()
        .find(|(p, _)| name == *p || name.strip_suffix(".exe") == Some(p))
    {
        // A program is given its arguments as they are typed, and every
        // one is held to its list: one in quotes or brackets is refused,
        // not passed over.
        if args.iter().any(|t| !matches!(t, Token::Word(_))) {
            return Err(format!(
                "an argument of `{name}` is in quotes or brackets: write a program's arguments plainly, without them. It is read with here as: {reads}"
            ));
        }
        let plain: Vec<&str> = words.iter().map(String::as_str).collect();
        if *base == "certutil" {
            certutil(&plain)?;
        }
        if !program(base, &plain) {
            return Err(format!("`{name}` is only read with here as: {reads}"));
        }
        return Ok(());
    }
    let name = ALIASES
        .iter()
        .find(|(a, _)| *a == name)
        .map_or(name, |(_, n)| n);
    if !is_cmdlet(name) {
        return Err(format!(
            "`{name}` is not on the list of commands that only read"
        ));
    }
    // A parameter can be shortened to any length that is still its own, so
    // it is met from its first letters.
    let given = |full: &str, least: usize| {
        words.iter().any(|w| {
            let w = w.split(':').next().unwrap_or(w);
            w.len() >= least && full.starts_with(w)
        })
    };
    // A pattern can match a property that holds a secret, whose name is then
    // nowhere in the line; and a table without its heads does not say.
    let texts = args.iter().filter_map(|t| match t {
        Token::Word(w) | Token::Text(w) => Some(w.as_str()),
        _ => None,
    });
    let pattern = |w: &str| w.contains(['*', '?']);
    if SHAPES.contains(&name) && name != "select-string" && texts.clone().any(pattern) {
        return Err("it asks for properties by a pattern: name each one".into());
    }
    let list: Vec<&str> = texts.collect();
    let mut of_properties = false;
    for w in &list {
        let low = w.to_ascii_lowercase();
        if low.starts_with('-') {
            if low.contains(':') && pattern(w) {
                return Err("it asks for every property: name each one with -Properties".into());
            }
            // `-Pr` is already Properties and nothing else.
            of_properties = low.len() >= 3 && "-properties".starts_with(low.trim_end_matches(':'));
        } else if of_properties && pattern(w) {
            return Err("it asks for every property: name each one with -Properties".into());
        }
    }
    if given("-hidetableheaders", 3) {
        return Err("a table without its heads does not say what it shows".into());
    }
    // A file is read only where it is a certificate or a request, which are
    // public; one that holds a private key as well is stopped on its way.
    if name == "get-content" {
        let file = match list.as_slice() {
            [f] | [f, _]
                if !f.starts_with('-')
                    && list[1..].iter().all(|a| a.eq_ignore_ascii_case("-raw")) =>
            {
                f
            }
            [p, f] if p.eq_ignore_ascii_case("-path") => f,
            _ => {
                return Err(
                    "Get-Content is taken with one file: Get-Content C:\\pki\\name.cer".into(),
                )
            }
        };
        if !public_file(file) {
            return Err(
                "only a certificate or a request is read as a file, named in full on the server's own disk (C:\\pki\\name.cer; .cer, .crt, .csr, .req)".into(),
            );
        }
    }
    if name == "foreach-object" && !matches!(args.first(), Some(Token::BlockOpen)) {
        // By a member's name it calls the member.
        return Err("ForEach-Object is taken only with a block: ForEach-Object { $_.Name }".into());
    }
    // Select-String reads files as readily as what it is handed: by a
    // second name, by -Path, -LiteralPath and their short forms (-LP,
    // -PSPath). It is taken after a bar, with the one text to look for.
    if name == "select-string" {
        const SWITCHES: [&str; 4] = ["-simplematch", "-casesensitive", "-notmatch", "-allmatches"];
        let (switches, patterns): (Vec<&Token>, Vec<&Token>) = args
            .iter()
            .partition(|t| matches!(t, Token::Word(w) if w.starts_with('-')));
        let known = switches.iter().all(
            |t| matches!(t, Token::Word(w) if SWITCHES.contains(&w.to_ascii_lowercase().as_str())),
        );
        let one = matches!(patterns.as_slice(), [Token::Word(_) | Token::Text(_)]);
        if !piped || !known || !one {
            return Err("Select-String is taken after a `|`, with the one text to look for and nothing that names a file: ... | Select-String 'text' (also -SimpleMatch, -CaseSensitive, -NotMatch, -AllMatches, written in full)".into());
        }
    }
    // `-C` is already ComputerName to a cmdlet with nothing else there.
    let other_names = ["-computername", "-cimsession", "-cn"]
        .iter()
        .any(|p| given(p, 2))
        || words.iter().any(|w| w.starts_with("-__"))
        || (name == "get-hotfix" && given("-ipaddress", 2))
        || (name.starts_with("get-cim") && given("-servername", 3));
    if (name != "test-netconnection" && name != "test-connection" && other_names)
        || (name == "test-connection"
            && (given("-source", 2) || given("-fcn", 2) || given("-src", 3)))
    {
        return Err(
            "it reads another computer through this one: name that computer as the target".into(),
        );
    }
    // A domain is another computer too: the one that answers for it.
    let least = if name.starts_with("get-gp") || name.starts_with("get-ad") {
        2
    } else {
        3
    };
    if given("-domainname", least) {
        return Err("it has the server sign in to a domain by name: leave the domain out for the server's own, or name one of this project's domain controllers with -Server".into());
    }
    if matches!(name, "get-addomain" | "get-adforest")
        && args.iter().enumerate().any(|(i, t)| {
            let option = |t: &&Token, full: &str| matches!(t, Token::Word(w) if w.len() >= 2 && full.starts_with(w.to_ascii_lowercase().split(':').next().unwrap_or("")));
            let of_server = i > 0 && option(&args[i - 1], "-server");
            !(of_server || option(t, "-server"))
        })
    {
        return Err(format!("`{name}` is read for the server's own domain, or with -Server for that of one of this project's domain controllers"));
    }
    if name.starts_with("get-net")
        && given("-policystore", 3)
        && list.iter().any(|w| w.contains('\\'))
    {
        return Err("a policy of the domain is read with Get-GPO".into());
    }
    if OPENS.contains(&name) {
        opens_here(name, args, piped)?;
    }
    if name == "get-command" && given("-showcommandinfo", 3) {
        return Err("it is not a plain read".into());
    }
    Ok(())
}

/// Cmdlets that open what a path names, which may be another computer's,
/// or that take a path where a name stands.
const OPENS: &[&str] = &[
    "get-acl",
    "get-command",
    "get-module",
    "get-winevent",
    "test-path",
];

/// Whether `path` is one on this computer, written in full: on a drive, or
/// in one of the stores PowerShell shows as one. Several, with commas
/// between them, each have to be.
fn local_path(path: &str) -> bool {
    const STORES: [&str; 5] = ["cert:", "hklm:", "hkcu:", "env:", "ad:"];
    let here = |p: &str| {
        let low = p.trim().to_ascii_lowercase();
        let b = low.as_bytes();
        let drive = b.len() >= 2
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b.len() == 2 || matches!(b[2], b'\\' | b'/'));
        (drive || STORES.iter().any(|s| low.starts_with(s))) && !low.contains("::")
    };
    let mut parts = path.split(',').filter(|p| !p.trim().is_empty()).peekable();
    parts.peek().is_some() && parts.all(here)
}

/// Whether what a cmdlet of [`OPENS`] is given is there to be looked at:
/// each path a text of its own on this computer, and nothing handed to it,
/// found or put together on the way.
fn opens_here(name: &str, args: &[&Token], piped: bool) -> Result<(), String> {
    const FOUND: &str = "the path it opens is put together or found on the way: write it in full, as a text of its own, on the server's own disk (C:\\pki)";
    if piped {
        return Err(FOUND.into());
    }
    // What a parameter of each that takes no path begins with.
    let plain: &[&str] = match name {
        "get-acl" => &["-audit", "-filter", "-include", "-exclude"],
        "test-path" => &[
            "-pathtype",
            "-isvalid",
            "-filter",
            "-include",
            "-exclude",
            "-newerthan",
            "-olderthan",
        ],
        "get-winevent" => &[
            "-logname",
            "-listlog",
            "-listprovider",
            "-providername",
            "-maxevents",
            "-filterxpath",
            "-filterxml",
            "-oldest",
            "-force",
        ],
        _ => &[],
    };
    let by_name = matches!(name, "get-command" | "get-module");
    // Whether the text that comes next is a path.
    let first = name == "get-acl" || name == "test-path";
    let mut path = first;
    for t in args {
        let value = match t {
            Token::Text(t) => t.clone(),
            Token::Word(w) if w.starts_with('-') => {
                let (option, joined) = w.split_once(':').map_or((w.as_str(), ""), |(o, v)| (o, v));
                let option = option.to_ascii_lowercase();
                path = first;
                if !by_name {
                    // `-Path` in full is never PathType.
                    let is_path = ["-path", "-literalpath", "-lp", "-pspath"]
                        .iter()
                        .any(|p| option.len() >= 2 && p.starts_with(option.as_str()));
                    let is_plain =
                        option.len() >= 2 && plain.iter().any(|p| p.starts_with(option.as_str()));
                    path = match (is_path, is_plain) {
                        (true, _) if option == "-path" || first || !is_plain => true,
                        (_, true) => false,
                        _ => {
                            return Err(format!(
                                "`{option}` is not something Corelens knows {name} to read with"
                            ))
                        }
                    };
                    // A switch is followed by nothing of its own.
                    if ["-audit", "-isvalid"]
                        .iter()
                        .any(|s| s.starts_with(option.as_str()))
                    {
                        path = first;
                    }
                }
                if joined.is_empty() {
                    continue;
                }
                joined.to_string()
            }
            Token::Word(w) => w.clone(),
            _ => return Err(FOUND.into()),
        };
        if value.starts_with("$_") {
            return Err(FOUND.into());
        }
        // A query of events can name a file to read them from.
        if value.contains('<') {
            let low = value.to_ascii_lowercase();
            if ["file:", "&#", "<!"].iter().any(|s| low.contains(s)) {
                return Err("its query names a file: read events by their log's name".into());
            }
        }
        if (path || by_name && value.contains(['\\', '/', ':'])) && !local_path(&value) {
            return Err(FOUND.into());
        }
        // More of the same list follows a comma.
        if !value.ends_with(',') {
            path = first;
        }
    }
    Ok(())
}

/// Whether a text names a share on another computer: two slashes that are
/// not inside a path on a drive of this one or a web address's. Opening one
/// makes the server sign in there with the account it was signed in to with.
fn names_a_share(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    if low.contains("\\unc\\") || low.contains("/unc/") {
        return true;
    }
    let c: Vec<char> = low.chars().collect();
    (1..c.len()).any(|i| {
        let pair = matches!(c[i - 1], '\\' | '/') && matches!(c[i], '\\' | '/');
        if !pair {
            return false;
        }
        let before: String = c[..i - 1].iter().collect();
        let Some(head) = before.strip_suffix(':') else {
            // Inside a path or a name, as in `EXAMPLE\\reader`.
            return !before.chars().last().is_some_and(|p| {
                p.is_ascii_alphanumeric() || matches!(p, '.' | ')' | '_' | '\\' | '/')
            });
        };
        let word = head
            .rsplit(|p: char| !(p.is_ascii_alphanumeric() || p == '-'))
            .next()
            .unwrap_or("");
        let drive = word.len() == 1 && c[i] == '\\';
        let web = matches!(word, "http" | "https" | "ldap" | "ldaps") && c[i] == '/';
        !(drive || web)
    })
}

/// No text of a read names a share on another computer, however it is
/// spelled; what a cmdlet opens by a path is held closer ([`opens_here`]).
fn stays_here(all: &[Token]) -> Result<(), String> {
    const SHARE: &str =
        "it names a share on another computer, where the server would sign in: read that computer itself";
    let texts = || {
        all.iter().filter_map(|t| match t {
            Token::Word(w) | Token::Text(w) => Some(w.as_str()),
            _ => None,
        })
    };
    if texts().any(names_a_share) {
        return Err(SHARE.into());
    }
    Ok(())
}

/// The other computers a read has the server sign in to, by the name the
/// line gives them: a directory cmdlet's `-Server`, certutil's `-config`.
/// Each has to be written plainly to be looked at.
pub fn other_computers(line: &str) -> Result<Vec<String>, String> {
    let all = tokens(line.trim())?;
    let has = |name: &str| {
        all.iter().any(|t| matches!(t, Token::Word(w) if w.eq_ignore_ascii_case(name) || w.eq_ignore_ascii_case(&format!("{name}.exe"))))
    };
    // -Server names who to ask by DNS, which takes no login.
    let only_dns = has("resolve-dnsname")
        && !all
            .iter()
            .any(|t| matches!(t, Token::Word(w) if w.to_ascii_lowercase().starts_with("get-")));
    let mut out = Vec::new();
    for (i, t) in all.iter().enumerate() {
        let Token::Word(w) = t else { continue };
        let low = w.to_ascii_lowercase();
        let (name, joined) = low
            .split_once(':')
            .map_or((low.as_str(), None), |(n, v)| (n, Some(v)));
        // From its first letter, which is enough for PowerShell where the
        // cmdlet has no other parameter that begins so; and by the names
        // Get-GPO and the CIM cmdlets have for the same.
        let server =
            !only_dns && name.len() >= 2 && ("-servername".starts_with(name) || name == "-dc");
        let config = name == "-config" && has("certutil");
        if !server && !config {
            continue;
        }
        let value = match (joined.filter(|v| !v.is_empty()), all.get(i + 1)) {
            (Some(v), _) => v.to_string(),
            (None, Some(Token::Word(v) | Token::Text(v))) => v.clone(),
            _ => return Err(format!("the computer after `{w}` is not written plainly")),
        };
        // `SERVER\CA` for certutil, `server:port` for a directory.
        let host = value.split(['\\', ':', '/']).next().unwrap_or("").trim();
        if host.is_empty() || host.contains('$') {
            return Err(format!("the computer after `{w}` is not written plainly"));
        }
        out.push(host.to_string());
    }
    Ok(out)
}

/// Whether `line` only reads, or why it is not taken as a read.
pub fn check(line: &str) -> Result<(), String> {
    let line = line.trim();
    if line.is_empty() {
        return Err("it is empty".into());
    }
    if line.len() > LONGEST {
        return Err(format!("it is longer than {LONGEST} characters"));
    }
    if let Some(c) = line.chars().find(|c| !(' '..='~').contains(c)) {
        return Err(if c == '\n' || c == '\r' {
            "it is more than one line: give each command as a call of its own".into()
        } else {
            "it holds a character that is not plain text (an accent, a curly quote, a tab)".into()
        });
    }
    if line.contains('`') {
        return Err("it uses a backtick, which changes how the next character is read".into());
    }
    let lower = line.to_ascii_lowercase();
    if let Some(n) = SECRET_NAMES.iter().find(|n| lower.contains(*n)) {
        return Err(format!("it asks for a secret (`{n}`)"));
    }
    if let Some(n) = NOT_READ_CLASSES.iter().find(|n| lower.contains(*n)) {
        return Err(format!("reading `{n}` changes the server"));
    }
    let all = tokens(line)?;
    stays_here(&all)?;
    // A file is shown whole or not at all: part of a private key has neither
    // the line it begins with nor the one it ends with to be known by.
    let reads_a_file =
        |t: &Token| matches!(t, Token::Word(w) if w.eq_ignore_ascii_case("get-content"));
    if all.iter().any(reads_a_file)
        && all
            .iter()
            .any(|t| !matches!(t, Token::Word(_) | Token::Text(_)))
    {
        return Err("Get-Content is taken by itself, with nothing before or after it".into());
    }
    let mut depth: Vec<bool> = Vec::new();
    let mut at_start = true;
    for (i, t) in all.iter().enumerate() {
        match t {
            Token::Open => {
                depth.push(false);
                at_start = true;
                continue;
            }
            Token::BlockOpen => {
                if at_start {
                    return Err("a block stands where a command should".into());
                }
                depth.push(true);
                at_start = true;
                continue;
            }
            Token::Close | Token::BlockClose => {
                if at_start {
                    return Err("its brackets are empty".into());
                }
                if depth.pop() != Some(*t == Token::BlockClose) {
                    return Err("its brackets do not match".into());
                }
                continue;
            }
            Token::Bar => {
                if at_start {
                    return Err("a command is missing beside a `|`".into());
                }
                at_start = true;
                continue;
            }
            _ => {}
        }
        if !at_start {
            continue;
        }
        at_start = false;
        if starts_plainly(t) {
            // A value is compared or passed on; a program's name in quotes
            // with arguments after it is neither.
            let value = matches!(t, Token::Text(_));
            if value
                && !matches!(
                    all.get(i + 1),
                    None | Some(Token::Bar | Token::Close | Token::BlockClose)
                )
            {
                let compares = matches!(all.get(i + 1), Some(Token::Word(w)) if COMPARES.contains(&w.to_ascii_lowercase().as_str()));
                if !compares {
                    return Err("a text in quotes stands where a command should".into());
                }
            }
            continue;
        }
        let Token::Word(name) = t else {
            return Err("a command is missing".into());
        };
        // Its arguments: to the bar or bracket that ends it, what stands
        // in brackets of its own passed over.
        let mut inner = 0usize;
        let mut args = Vec::new();
        for a in &all[i + 1..] {
            match a {
                Token::Open | Token::BlockOpen => {
                    if inner == 0 {
                        args.push(a);
                    }
                    inner += 1;
                }
                Token::Close | Token::BlockClose => {
                    if inner == 0 {
                        break;
                    }
                    inner -= 1;
                }
                Token::Bar if inner == 0 => break,
                a if inner == 0 => args.push(a),
                _ => {}
            }
        }
        let piped = i > 0 && all[i - 1] == Token::Bar;
        check_command(&name.to_ascii_lowercase(), &args, piped)?;
    }
    // A RADIUS client's own listing holds its shared secret, on a line that
    // can run on without its name: the columns are named.
    if lower.contains("get-npsradiusclient") {
        let names = all.windows(2).any(|p| {
            p[0] == Token::Bar
                && matches!(&p[1], Token::Word(w) if matches!(w.to_ascii_lowercase().as_str(), "select" | "select-object"))
        });
        if !names || !lower.starts_with("get-npsradiusclient") {
            return Err("a RADIUS client is read with its columns named: Get-NpsRadiusClient | Select-Object Name, Address, Enabled".into());
        }
        let after = all.iter().position(|t| *t == Token::Bar).unwrap_or(0);
        if !matches!(&all[after + 1], Token::Word(w) if w.to_ascii_lowercase().starts_with("select"))
        {
            return Err(
                "the first thing after Get-NpsRadiusClient names its columns with Select-Object"
                    .into(),
            );
        }
    }
    if !depth.is_empty() {
        return Err("its brackets do not match".into());
    }
    if at_start {
        return Err("a command is missing after a `|`".into());
    }
    Ok(())
}

/// What a server printed, with the values of names that hold a secret
/// taken out. Where such a name heads a table its values cannot be told
/// from the rest, and nothing of the answer is shown.
pub fn without_secrets(out: &str) -> String {
    let named = |l: &str| {
        let l = l.to_ascii_lowercase();
        let joined = l.replace(' ', "");
        SECRET_NAMES
            .iter()
            .any(|n| l.contains(n) || joined.contains(n))
    };
    let mut lines = Vec::new();
    let mut inside = false;
    for l in out.lines() {
        if named(l) {
            // `Name : value`, or the same as JSON.
            let Some(at) = l.find(':').filter(|at| named(&l[..*at])) else {
                return "[The answer names a secret in a table, so none of it is shown. Ask for the other columns by name with Select-Object.]".into();
            };
            lines.push(format!("{}: {}", &l[..at], crate::mcp::redact::MARK));
            inside = true;
            continue;
        }
        // A long value of a list runs on, set in under itself.
        if inside && l.starts_with("      ") && !l.contains(" : ") {
            continue;
        }
        inside = false;
        lines.push(l.to_string());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_reads_are_taken() {
        for l in [
            "Get-ADGroupMember 'Firewall-Admins' | Select-Object SamAccountName",
            "Get-ADUser -Filter * -Properties Enabled, LockedOut | Where-Object { $_.Enabled -eq $true } | Sort-Object Name",
            "Get-ADUser -Filter 'Name -like \"svc*\"'",
            "(Get-ADGroup Admins).SID.Value",
            "(Get-ADGroup Admins).DistinguishedName",
            "Get-WinEvent -MaxEvents 20 -LogName Security | Where-Object { $_.Id -eq 6272 -or ($_.Id -eq 6273) } | Format-List TimeCreated, Message",
            "Get-ChildItem Cert:\\LocalMachine\\My".replace("Get-ChildItem", "Test-Path").as_str(),
            "Test-NetConnection dc-1.example.net -Port 636",
            "Test-NetConnection -ComputerName dc-1.example.net -Port 636",
            "Get-Service NTDS, IAS | ft Name, Status",
            "Get-ADUser jo | % { $_.Name }",
            "Get-NpsRadiusClient | Select-Object Name, Address, Enabled",
            "Get-ADUser jo | Where-Object { -not ($_.LockedOut) }",
            "certutil -dump C:\\pki\\fwd-trust.cer",
            "certutil -config DC-1\\EXAMPLE-CA -cainfo",
            "certutil -view -out RequestID,CommonName",
            "certutil -store My",
            "certutil -getreg CA\\ValidityPeriodUnits",
            "nltest /dsgetdc:example.net",
            "gpresult /r /scope computer",
            "auditpol /get /category:*",
            "netsh advfirewall show allprofiles",
            "Get-Service | Out-String | Select-String 'Running'",
            "Get-Service | Out-String | Select-String Running -SimpleMatch",
            "Get-Content C:\\pki\\fw.cer",
            "Get-Content 'C:\\pki\\fw.csr' -Raw",
            "certutil -config 'DC-1\\EXAMPLE-CA' -catemplates".replace("-config 'DC-1\\EXAMPLE-CA' ", "").as_str(),
            "netsh nps show np",
            "w32tm /query /status",
            "whoami",
            "ipconfig /all",
        ] {
            assert_eq!(check(l), Ok(()), "{l}");
        }
    }

    /// PowerShell joins a quoted text to the word it touches, so a name cut in
    /// two by a quote is not the name that runs, nor the secret that is asked
    /// for. None is a read.
    #[test]
    fn a_name_cut_by_a_quote_is_not_a_read() {
        for l in [
            r"Get-AD'\..\..\..\..\Windows\System32\cmd.exe' /c whoami",
            r#"Get-AD"\..\..\..\..\Windows\System32\cmd.exe" /c whoami"#,
            r"Get-AD''User jo",
            r"'Get-AD'User jo",
            r"Get-NpsRadiusClient | Select-Object -ExpandProperty Shared'Secret'",
            r"Get-NpsRadiusClient | Select-Object -ExpandProperty 'Shared'Secret",
            r"Get-NpsRadiusClient | Select-Object -ExpandProperty 'Shared''Secret'x",
            r"Get-NpsRadiusClient | Select-Object Name,Shared'Secret'",
            r"(Get-NpsRadiusClient).Shared'Secret'",
            r"(Get-NpsRadiusClient).'Shared'Secret",
            r"Get-CimInstance Win32_'Product'",
            r"Get-ADComputer pc -Properties (Get-Date)'x'",
        ] {
            assert!(check(l).is_err(), "{l}");
        }
        for l in [
            r"Get-ADUser -Identity:'jo'",
            r"Get-ADUser jo -Properties 'Name','Enabled'",
            r"Get-ADUser jo -Properties Name,'Enabled',Title",
            r"(Get-ADGroup Admins).DistinguishedName",
        ] {
            assert_eq!(check(l), Ok(()), "{l}");
        }
    }

    /// The server signs in, with the login it was reached with, to whatever
    /// share a path names: no spelling of one is a read.
    #[test]
    fn a_path_on_another_computer_is_not_a_read() {
        for l in [
            r"Test-Path \\192.0.2.66\x",
            r"Test-Path '\\192.0.2.66\x'",
            r"Test-Path //192.0.2.66/x",
            r"Test-Path \/192.0.2.66/x",
            r"Test-Path -Path:\\192.0.2.66\x",
            r"Test-Path -P:\\192.0.2.66\x",
            r"Test-Path C:\a,\\192.0.2.66\x",
            r"Test-Path 'Microsoft.PowerShell.Core\FileSystem::\\192.0.2.66\x'",
            r"Test-Path '\\?\UNC\192.0.2.66\x'",
            r"Test-Path '\??\UNC\192.0.2.66\x'",
            r"Test-Path ('\' + '\192.0.2.66\x')",
            r"Test-Path ('{0}{0}192.0.2.66' -f '\')",
            r"Get-Acl \\192.0.2.66\x",
            r"Get-WinEvent -Path \\192.0.2.66\x\a.evtx",
            r"'\\192.0.2.66\x' | Get-Acl",
            r"Get-ADUser jo -Properties HomeDirectory | % { Test-Path $_.HomeDirectory }",
            r"Test-Path a\\192.0.2.66\x",
            r"Test-Path ('x\192.0.2.66\x' -csplit 'x')",
            r"Get-ADUser jo | Test-Path",
            r"Test-Path -LP \\192.0.2.66\x",
            r"Test-Path Remote:\192.0.2.66",
            r"Test-Path 'FileSystem::C:\x'",
            r"Get-WinEvent -Pa a\192.0.2.66\x.evtx",
            r"Get-WinEvent -Path ('\' + '\192.0.2.66\x\a.evtx')",
            r"Get-ADUser jo -Properties HomeDirectory | Get-WinEvent",
            r#"Get-WinEvent -FilterXml '<QueryList><Query Path="file://C:\x.evtx"/></QueryList>'"#,
            r#"Get-WinEvent -FilterXml '<QueryList><Query Path="fil&#101;://x"/></QueryList>'"#,
            r"Get-Command ('\' + '\192.0.2.66\x\a.exe')",
            r"Get-Module -ListAvailable ('\' + '\192.0.2.66\x')",
            r"Get-Command -Name a\b",
        ] {
            assert!(check(l).is_err(), "{l}");
        }
        for l in [
            r"Test-Path C:\pki",
            r"Test-Path Cert:\LocalMachine\My",
            r"Get-Acl C:\pki | Format-List Owner",
            r"Get-ADUser jo | Where-Object { $_.Name -eq 'EXAMPLE\jo' }",
            r"Get-WinEvent -MaxEvents 5 -LogName Security | Where-Object { $_.Id -eq 1 }",
            r"Get-WinEvent -Path C:\logs\a.evtx -MaxEvents 5",
            r"Get-WinEvent -ProviderName Microsoft-Windows-NPS -MaxEvents 5",
            r"Get-WinEvent -ListLog *",
            r"Get-WinEvent 'Microsoft-Windows-CertificationAuthority/Operational' -MaxEvents 5",
            r#"Get-WinEvent -FilterXml '<QueryList><Query Path="Security"/></QueryList>'"#,
            r"Test-Path -Path C:\pki -PathType Container",
            r"Test-Path -LiteralPath 'C:\Program Files (x86)\x'",
            r"Test-Path HKLM:\SOFTWARE\Microsoft",
            r"Get-Acl -Path C:\pki, D:\logs",
            r"Get-Acl AD:\",
            r"Get-Command Get-ADUser",
            r"Get-Module -ListAvailable ActiveDirectory",
        ] {
            assert_eq!(check(l), Ok(()), "{l}");
        }
    }

    #[test]
    fn the_other_computers_a_read_signs_in_to_are_named() {
        let of = |l: &str| other_computers(l);
        assert_eq!(of("Get-ADUser jo -Server dc-9"), Ok(vec!["dc-9".into()]));
        assert_eq!(of("Get-ADUser jo -Serv:dc-9:3268"), Ok(vec!["dc-9".into()]));
        assert_eq!(of("Get-ADUser jo -Server 'dc-9'"), Ok(vec!["dc-9".into()]));
        assert_eq!(
            of("certutil -config DC-1\\EXAMPLE-CA -cainfo"),
            Ok(vec!["DC-1".into()])
        );
        assert!(of("Get-ADUser jo -Server (Get-Date)").is_err());
        for l in [
            "Get-ADDomain -S dc-9",
            "Get-ADDomain -Se:dc-9",
            "Get-GPO -All -DC dc-9",
            "Get-CimInstance Win32_BIOS -ServerName dc-9",
        ] {
            assert_eq!(of(l), Ok(vec!["dc-9".into()]), "{l}");
        }
        assert_eq!(
            of("Resolve-DnsName a.example.net -Server 192.0.2.1"),
            Ok(vec![])
        );
        assert_eq!(of("Get-ADUser jo"), Ok(vec![]));
    }

    #[test]
    fn a_read_of_another_computer_or_domain_is_not_taken() {
        for l in [
            "Get-Service -C 192.0.2.66",
            "Get-Service -Co 192.0.2.66",
            "Get-Process -Cn 192.0.2.66",
            "Get-HotFix -IPAddress 192.0.2.66",
            "Get-HotFix -__SERVER 192.0.2.66",
            "Get-CimInstance Win32_BIOS -ServerName 192.0.2.66",
            "Test-Connection dc-1 -Source 192.0.2.66",
            "Test-Connection dc-1 -S 192.0.2.66",
            "Get-GPO -All -Domain other.example.net",
            "Get-GPO -All -D other.example.net",
            "Get-GPO -All -DomainName other.example.net",
            "Get-ADDomain other.example.net",
            "Get-ADForest -Identity other.example.net",
            "Get-ADDomainController -Discover -DomainName other.example.net",
            r"Get-NetFirewallRule -PolicyStore other.example.net\Default",
            "nltest /dclist:other.example.net",
        ] {
            assert!(check(l).is_err(), "{l}");
        }
        for l in [
            "Get-GPO -All",
            "Get-ADDomain",
            "(Get-ADDomain).DNSRoot",
            "Get-ADDomain -Server dc-1",
            "Get-ADForest | Select-Object Name",
            "Get-ADDomainController -Filter *",
            "Test-Connection dc-1 -Count 2",
            "Get-NetFirewallRule -PolicyStore ActiveStore",
            "Get-NetIPAddress -IPAddress 192.0.2.1",
            "Get-Service -DisplayName 'Network Policy Server'",
        ] {
            assert_eq!(check(l), Ok(()), "{l}");
        }
    }

    #[test]
    fn what_changes_something_is_not_a_read() {
        for l in [
            "New-ADGroup Admins",
            "Remove-ADUser jo",
            "Set-ADUser jo -Enabled $false",
            "Get-ADUser jo | Remove-ADUser",
            "Get-ADUser jo | Set-ADUser -Enabled $true",
            "Get-ADUser jo | ForEach-Object { Remove-ADUser $_ }",
            "Get-ADUser jo | Where-Object { Remove-ADUser jo }",
            "Get-ADUser (Remove-ADUser jo)",
            "Get-ADUser jo | Where-Object { $_.Name -eq (Remove-ADUser jo) }",
            "Restart-Service IAS",
            "Stop-Computer",
            "ipconfig /release",
            "whoami /all /x | Remove-Item a",
            "certutil -delstore my 1",
            "certutil -dump a.cer -delstore",
            "certutil -setreg CA\\ValidityPeriodUnits 5",
            "netsh nps add np name=\"x\"",
            "netsh nps reset",
            "w32tm /query /status /config",
            "certreq -submit a b",
            "gpupdate /force",
        ] {
            assert!(check(l).is_err(), "{l}");
        }
    }

    #[test]
    fn no_way_round_the_list_is_taken() {
        for l in [
            "Get-Date; Remove-ADUser jo",
            "Get-Date\nRemove-ADUser jo",
            "Get-Date || Remove-ADUser jo",
            "& 'Remove-ADUser' jo",
            ". .\\x.ps1",
            ".\\x.ps1",
            "C:\\x\\Get-Date",
            "iex 'Remove-ADUser jo'",
            "Invoke-Expression 'x'",
            "Get-Date | iex",
            "'Remove-ADUser jo' | Invoke-Expression",
            "powershell -c x",
            "cmd /c del x",
            "Get-ADUser \"$(Remove-ADUser jo)\"",
            "Get-ADUser $(Remove-ADUser jo)",
            "Get-ADUser @(Remove-ADUser jo)",
            "Get-ADUser jo > c:\\x",
            "Get-ADUser jo | Out-File c:\\x",
            "Get-ADUser jo | Tee-Object c:\\x",
            "Get-ADUser jo | Export-Csv c:\\x",
            "(Get-Process x).Kill()",
            "(Get-Process x).Kill ()".replace(" (", "(").as_str(),
            "Get-Process x | ForEach-Object Kill",
            "Get-Process x | % Kill",
            "Get-Process x | % -MemberName Kill",
            "Get-Process x | ForEach-Object { $_.Kill() }",
            "[IO.File]::Delete('x')",
            "$x = 1",
            "$x",
            "Get-ADUser $env:USERNAME",
            "Get-ADUser jo | Where-Object { $input }",
            "Get-Da`te",
            "Get-ADUser jo --% x",
            "Get-ADUser jo # x",
            "Get-ADUser \u{2018}jo\u{2019}",
            "Get-ADUser jo |",
            "| Get-ADUser jo",
            "Get-ADUser (",
            "Get-ADUser (jo))",
            "Get-ADUser (jo }",
            "{ Get-Date }",
            "",
            "Get-CimInstance Win32_Process -ComputerName other",
            "Get-CimInstance Win32_Process -Comp other",
            "certutil -config - -view",
            "'certutil' -delstore",
            "Get-Date | Select-String x -Path c:\\secret.txt",
            "Get-Content c:\\secret.txt",
            "Get-Content c:\\a.cer, c:\\secret.txt",
            "Get-Content c:\\*.cer",
            "Get-Content c:\\secret.txt,c:\\a.cer",
            "Get-Content 'c:\\secret.txt,c:\\a.cer'",
            "Get-Content c:\\secret.txt:a.cer",
            "Get-Content \\\\192.0.2.9\\share\\a.cer",
            "Get-Content //192.0.2.9/share/a.cer",
            "Get-Content $home\\a.cer",
            "Get-Content c:\\[a-z].cer",
            "Get-Content a.cer",
            "Get-Content c:\\a.crt | Select-Object -Skip 1 -First 10",
            "Get-ChildItem c:\\pki | ForEach-Object { Get-Content c:\\a.crt }",
            "(Get-Content c:\\a.crt)",
            "Get-Content c:\\key.pem",
            "Get-Content -Path c:\\secret.txt -Filter x.cer",
            "Get-ItemProperty HKLM:\\x",
            "Get-Credential",
        ] {
            assert!(check(l).is_err(), "{l:?}");
        }
    }

    #[test]
    fn a_name_that_begins_like_a_read_and_is_a_path_is_not_a_command() {
        for l in [
            "get-net\\..\\..\\..\\Windows\\System32\\cmd.exe /c 'del x'",
            "Get-Net/../cmd.exe",
            "Get-AD.exe",
            "Get-ADUser.cmd jo",
            "Get-Net:x",
            "Get-Date | get-net\\..\\x",
            "Get-ADUser jo | Where-Object { get-dns\\x }",
            "Get-ADUser (get-ca.bat)",
            "Get-AD-User jo",
            "Get-",
            "-Date",
        ] {
            assert!(check(l).is_err(), "{l}");
        }
        assert!(verb_noun("get-aduser") && !verb_noun("get-ad\\user"));
    }

    #[test]
    fn a_program_is_held_to_its_list_whether_or_not_an_argument_is_in_quotes() {
        for l in [
            "netsh advfirewall 'export' show",
            "netsh interface 'set' interface x show interface",
            "netsh 'advfirewall' show allprofiles",
            "certutil -dump C:\\pki\\a.cer '-split'",
            "certutil '-delstore' -dump C:\\pki\\a.cer",
            "w32tm /query '/config'",
            "w32tm /query /status '/register'",
            "whoami '/all'",
            "ipconfig (Get-Date)",
            "whoami { x }",
        ] {
            let why = check(l).unwrap_err();
            assert!(why.contains("quotes or brackets"), "{l}: {why}");
        }
    }

    #[test]
    fn nothing_may_follow_a_programs_read() {
        for l in [
            "ipconfig /all /release",
            "ipconfig /all /renew",
            "gpresult /r /s other",
            "gpresult /r /scope",
            "whoami /all /x",
            "w32tm /query /status /computer:other",
            "w32tm /query",
            "certutil -dump secret.txt",
            "certutil -dump a.cer",
            "certutil -dump C:\\pki\\key.pfx",
            "certutil -dump C:\\pki\\a.cer C:\\pki\\b.cer",
            "certutil -verify \\\\192.0.2.9\\share\\a.cer",
            "certutil -verify -urlfetch C:\\pki\\a.cer",
            "certutil -dump -store My",
            "certutil -v",
            "certutil -catemplates x",
            "certutil -dump C:\\pki\\a.cer -out x",
            "certutil -config -x -cainfo",
            "certutil -view restore",
            "netsh interface show interface x",
            "netsh advfirewall show allprofiles state x",
            "netsh interface ip show config",
            "nltest /dsgetdc:example.net /force",
            "nltest /dsgetdc:",
            "nltest /sc_reset:example.net",
            "auditpol /get /category:* /sd",
            "auditpol /set /category:*",
            "repadmin /showrepl other",
            "repadmin /syncall",
            "hostname x",
        ] {
            assert!(check(l).is_err(), "{l}");
        }
    }

    #[test]
    fn select_string_looks_in_what_it_is_handed_and_in_no_file() {
        for l in [
            "Select-String x C:\\secret.txt",
            "Select-String x",
            "Get-Date | Select-String x C:\\secret.txt",
            "Get-Date | Select-String x -LP C:\\secret.txt",
            "Get-Date | Select-String x -PSPath C:\\secret.txt",
            "Get-Date | Select-String x -Pa C:\\secret.txt",
            "Get-Date | Select-String x -Li C:\\secret.txt",
            "Get-Date | Select-String -Pattern x -Path C:\\secret.txt",
            "Get-Date | Select-String x -InputObject y",
            "Get-Date | Select-String",
            "Get-Date | ForEach-Object { Select-String x }",
            "Get-Date | Where-Object { (Select-String x C:\\secret.txt) }",
        ] {
            assert!(check(l).is_err(), "{l}");
        }
    }

    #[test]
    fn short_forms_and_reads_that_do_more_are_refused() {
        for l in [
            "Get-ADUser jo -Pr *",
            "Get-ADUser jo -Pro *",
            "Get-ADUser jo -Pr:*",
            "Get-ADUser jo -Properties userPassword",
            "Get-ADUser jo -Properties unixUserPassword",
            "Get-ADUser jo -Properties msSFU30Password",
            "Get-ADReplAccount -All",
            "Get-ADReplicationAttributeMetadata jo",
            "Get-ADDBAccount -All",
            "Get-ADKeyCredential x",
            "Get-NetView",
            "Get-CimInstance Win32_Process -cn other",
            "Get-CimInstance Win32_Process -CN:other",
            "Get-CimInstance Win32_Process -Co other",
            "Get-CimInstance Win32_Process -Ci other",
            "Get-CimInstance Win32_Product",
            "Get-CimInstance -ClassName 'Win32_Product'",
            "gcim win32_product",
        ] {
            assert!(check(l).is_err(), "{l}");
        }
        assert_eq!(check("Get-ADUser jo -Properties Enabled"), Ok(()));
        assert_eq!(check("Get-NetAdapter"), Ok(()));
    }

    #[test]
    fn a_secret_is_neither_asked_for_nor_shown() {
        for l in [
            "Get-NpsRadiusClient | Select-Object Name, SharedSecret",
            "Get-ADComputer pc -Properties ms-Mcs-AdmPwd",
            "Get-ADComputer pc -Properties msLAPS-Password",
        ] {
            assert!(check(l).unwrap_err().contains("secret"), "{l}");
        }
        // Nor by a pattern, without its name, or as a file.
        for l in [
            "Get-ADComputer pc -Properties * | Format-Table 'ms-Mcs-AdmPw*'",
            "Get-ADComputer pc -Properties *",
            "Get-ADComputer pc -Prop *",
            "Get-ADComputer pc | Format-Table -HideTableHeaders Name",
            "Get-ADComputer pc | ForEach-Object { $_.PSObject.Properties.Value }",
            "(Get-ADComputer pc).PSObject.Properties",
            "Get-NpsRadiusClient",
            "Get-NpsRadiusClient | Out-String | Select-String x",
            "Get-NpsRadiusClient | Format-Table 'SharedSec*'",
            "Get-NpsRadiusClient | Select-Object *",
            "netsh nps show client",
            "netsh nps show config",
            "certutil -store My 0 C:\\x.cer",
        ] {
            assert!(check(l).is_err(), "{l}");
        }
        assert!(!without_secrets("Shared secret = not-a-real-value").contains("not-a-real"));
        let shown = without_secrets(
            "Name         : fw\nSharedSecret : not-a-real-value\n               and-more\nEnabled      : True",
        );
        assert!(
            !shown.contains("not-a-real") && !shown.contains("and-more"),
            "{shown}"
        );
        assert!(shown.contains("Enabled      : True"));
        let table = without_secrets("Name SharedSecret\n---- ----\nfw   not-a-real-value");
        assert!(!table.contains("not-a-real"));
        assert_eq!(without_secrets("Name : fw"), "Name : fw");
    }
}
