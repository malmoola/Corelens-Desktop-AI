//! Reading a draw.io (diagrams.net) drawing as a topology.
//!
//! The result is the same `VisioImport` the Visio reader produces, so the
//! import panel previews, corrects and places both the same way — one set of
//! rules for turning a picture into devices and links, not two.
//!
//! **Written against drawings saved by draw.io itself** — the examples the
//! draw.io project publishes, from the web app, the desktop app and Google
//! Drive, versions 7.7 to 24.8. What they showed:
//!
//! * A page's model is either plain XML inside `<diagram>` or compressed:
//!   base64 of raw deflate of the URL-encoded XML. Both are in the wild, even
//!   within the last few years.
//! * **Most lines are not attached to anything.** In the bus-topology example
//!   sixteen of seventeen edges have no `source` or `target`, only a
//!   `sourcePoint` and a `targetPoint`. Such a line is joined to the device its
//!   end sits on, and marked as inferred rather than stated.
//! * Labels are HTML (`eth0:<br>xx.xxx`, `Server Farm<div>with firewalls</div>`).
//! * A shape inside a container — a rack — has coordinates relative to it.
//! * Areas and captions are plain vertices too: a filled rectangle labelled
//!   "Enterprise Networks", a `text;` cell. They are not devices.
//! * Bends are `<Array as="points">` inside the edge's geometry.
//! * A bus is often a line with other lines ending on it (the Veeam and bus
//!   examples). That joins no two devices, so it is reported, not guessed at.
//! * An AWS VPC or subnet is a stencil shape too (`mxgraph.aws4.group`), and is
//!   an area.

use std::collections::HashMap;

use crate::visio_import::{
    addresses_in, left_out, name_without_address, ImportedDevice, ImportedLink, ImportedPage,
    TextStyle, VisioImport, OWN_KINDS,
};

/// Diagram pixels to the inches the shared model measures in.
const PX_PER_INCH: f64 = 96.0;
/// How far a loose line's end may sit from a shape and still be taken to
/// touch it, in pixels.
const TOUCH: f64 = 12.0;

/// `a%20b` → `a b`, as `decodeURIComponent` does, over UTF-8.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The most one page may unpack to, and every page of a file together: a few
/// kilobytes of a drawing can otherwise name more memory than there is.
const MAX_PAGE: u64 = 64 * 1024 * 1024;
const MAX_UNPACKED: u64 = 256 * 1024 * 1024;

/// A compressed page: base64, then raw deflate, then URL-encoded text.
/// `room` is what is left of the file's whole allowance.
fn inflate_page(text: &str, room: &mut u64) -> Result<String, String> {
    use base64::Engine;
    use std::io::Read;
    let packed = base64::engine::general_purpose::STANDARD
        .decode(text.split_whitespace().collect::<String>())
        .map_err(|e| format!("a page is not base64: {e}"))?;
    let mut inflated = String::new();
    flate2::read::DeflateDecoder::new(packed.as_slice())
        .take(MAX_PAGE.min(*room) + 1)
        .read_to_string(&mut inflated)
        .map_err(|e| format!("a page could not be decompressed: {e}"))?;
    let size = inflated.len() as u64;
    if size > MAX_PAGE.min(*room) {
        return Err("it unpacks to more than a drawing holds".into());
    }
    *room -= size;
    Ok(percent_decode(&inflated))
}

/// `key=value;key2=value2;flag;` as a map; a bare word maps to itself.
fn style_map(style: &str) -> HashMap<String, String> {
    style
        .split(';')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (k.to_string(), v.to_string()),
            None => (p.to_string(), p.to_string()),
        })
        .collect()
}

/// A label's text: HTML tags gone, line breaks as spaces, entities read.
fn plain_label(value: &str) -> String {
    let with_breaks = value
        .replace("<br>", " ")
        .replace("<br/>", " ")
        .replace("<div>", " ")
        .replace("</div>", " ")
        .replace("<p>", " ")
        .replace("</p>", " ");
    // Only what looks like a tag is a tag: `Gi0/0 <> Gi1/0/1` is a label.
    let mut out = String::new();
    let mut in_tag = false;
    let chars: Vec<char> = with_breaks.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if !in_tag
            && c == '<'
            && chars
                .get(i + 1)
                .is_some_and(|n| n.is_ascii_alphabetic() || *n == '/' || *n == '!')
        {
            in_tag = true;
        } else if in_tag && c == '>' {
            in_tag = false;
        } else if !in_tag {
            out.push(c);
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A Corelens device type from a draw.io shape name and label.
pub fn device_type_for_shape(shape: &str, label: &str) -> &'static str {
    let s = format!(
        "{} {}",
        shape.to_ascii_lowercase().replace(['.', '_'], " "),
        label.to_ascii_lowercase()
    );
    const RULES: &[(&[&str], &str)] = &[
        (
            &["wireless lan controller", "wlc", "wireless controller"],
            "wireless-controller",
        ),
        (
            &[
                "access point",
                "wireless hub",
                "wireless router",
                "antenna",
                "wifi",
            ],
            "access-point",
        ),
        (&["firewall"], "firewall"),
        (&["load balancer", "netscaler"], "load-balancer"),
        (&["router"], "router"),
        (&["layer 3 switch", "l3 switch", "multilayer"], "l3-switch"),
        (&["core switch"], "core-switch"),
        (&["switch", " hub", "bridge"], "l2-switch"),
        (&["patch panel"], "patch-panel"),
        (&["pdu"], "pdu"),
        (&[" ups"], "ups"),
        (&["storage", " nas", " san", "disk"], "storage"),
        (&["database"], "database"),
        (&["virtual", " vm "], "vm"),
        (
            &[
                "server",
                "mainframe",
                "blade",
                "rack ibm",
                "rack oracle",
                "rack dell",
                "rack hp",
            ],
            "server",
        ),
        (&["printer"], "printer"),
        (&["phone"], "ip-phone"),
        (&["camera", "cctv"], "camera"),
        (&["cloud", "internet"], "internet"),
        (
            &[
                "laptop",
                "desktop",
                " pc",
                "workstation",
                "terminal",
                "client",
                "monitor",
                "tablet",
                "mobile",
            ],
            "endpoint",
        ),
    ];
    RULES
        .iter()
        .find(|(words, _)| words.iter().any(|w| s.contains(w)))
        .map_or("generic", |(_, t)| t)
}

struct Cell<'a> {
    id: String,
    parent: String,
    label: String,
    style: HashMap<String, String>,
    vertex: bool,
    edge: bool,
    source: Option<String>,
    target: Option<String>,
    geometry: Option<roxmltree::Node<'a, 'a>>,
}

fn num(n: roxmltree::Node, name: &str) -> f64 {
    n.attribute(name)
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0)
}

/// The two ports of a line Corelens wrote. It writes any two port names as
/// this pair, `ha1 <> ha1` and `vmnic0 <> Te1/0/10` as well as those a
/// reader could tell for ports by their look.
fn own_pair(label: &str) -> Option<(String, String)> {
    let (a, b) = label.split_once(" <> ")?;
    let (a, b) = (a.trim(), b.trim());
    (!a.is_empty() && !b.is_empty()).then(|| (a.to_string(), b.to_string()))
}

/// `ours`: the file says Corelens wrote it.
fn read_page(xml: &str, name: &str, ours: bool) -> Result<(ImportedPage, Vec<String>), String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| format!("{name}: {e}"))?;
    let mut cells: Vec<Cell> = Vec::new();
    for node in doc.descendants().filter(|n| n.has_tag_name("mxCell")) {
        // A cell wrapped in <object> or <UserObject> takes its id and label
        // from the wrapper, which is where custom data lives too.
        let wrapper = node
            .parent_element()
            .filter(|p| p.has_tag_name("object") || p.has_tag_name("UserObject"));
        let id = wrapper
            .and_then(|w| w.attribute("id"))
            .or_else(|| node.attribute("id"))
            .unwrap_or_default()
            .to_string();
        let label = wrapper
            .and_then(|w| w.attribute("label"))
            .or_else(|| node.attribute("value"))
            .unwrap_or_default();
        cells.push(Cell {
            id,
            parent: node.attribute("parent").unwrap_or_default().to_string(),
            label: plain_label(label),
            style: style_map(node.attribute("style").unwrap_or_default()),
            vertex: node.attribute("vertex") == Some("1"),
            edge: node.attribute("edge") == Some("1"),
            source: node.attribute("source").map(str::to_string),
            target: node.attribute("target").map(str::to_string),
            geometry: node.children().find(|c| c.has_tag_name("mxGeometry")),
        });
    }
    let by_id: HashMap<&str, &Cell> = cells.iter().map(|c| (c.id.as_str(), c)).collect();

    // Absolute position of a cell's origin: its own offset plus every
    // containing vertex's.
    let origin = |id: &str| -> (f64, f64) {
        let (mut x, mut y) = (0.0, 0.0);
        let mut at = by_id.get(id).map(|c| c.parent.as_str());
        let mut hops = 0;
        while let Some(p) = at.and_then(|p| by_id.get(p)) {
            if !p.vertex || hops > 64 {
                break;
            }
            if let Some(g) = p.geometry {
                x += num(g, "x");
                y += num(g, "y");
            }
            at = Some(p.parent.as_str());
            hops += 1;
        }
        (x, y)
    };
    // A vertex's box on the page, in pixels.
    let boxes: HashMap<&str, (f64, f64, f64, f64)> = cells
        .iter()
        .filter(|c| c.vertex)
        .filter_map(|c| {
            let g = c.geometry?;
            let (ox, oy) = origin(&c.id);
            Some((
                c.id.as_str(),
                (
                    ox + num(g, "x"),
                    oy + num(g, "y"),
                    num(g, "width"),
                    num(g, "height"),
                ),
            ))
        })
        .collect();

    let is_text = |c: &Cell| {
        c.style.contains_key("text")
            || c.style.get("shape").is_some_and(|s| s == "text")
            || c.style.contains_key("edgeLabel")
    };
    // A stencil shape, but not a group: an AWS VPC or subnet is drawn as
    // `mxgraph.aws4.group` and is an area, not a device.
    let has_shape = |c: &Cell| {
        let shape = c.style.get("shape").map(String::as_str).unwrap_or("");
        !shape.contains("group")
            && (shape.starts_with("mxgraph.") || shape == "image" || c.style.contains_key("image"))
    };
    // The kind Corelens wrote on it, which survives an edit in draw.io.
    let kind_of = |c: &Cell| -> Option<&'static str> {
        let said = c.style.get("corelensType")?;
        OWN_KINDS.iter().map(|(k, _)| *k).find(|k| k == said)
    };
    // The shape a loose line's end touches: the smallest box within reach
    // that is a drawn shape, so a zone behind a device does not win.
    let touching = |x: f64, y: f64| -> Option<String> {
        cells
            .iter()
            .filter(|c| c.vertex && !is_text(c) && has_shape(c))
            .filter_map(|c| {
                let (bx, by, w, h) = *boxes.get(c.id.as_str())?;
                let dx = (bx - x).max(0.0).max(x - (bx + w));
                let dy = (by - y).max(0.0).max(y - (by + h));
                ((dx * dx + dy * dy).sqrt() <= TOUCH).then(|| (w * h, c.id.clone()))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id)
    };

    let mut warnings = Vec::new();
    let mut links = Vec::new();
    // Which link each line became, for the text written beside a line.
    let mut of_line: HashMap<&str, usize> = HashMap::new();
    let mut loose = 0;
    for e in cells.iter().filter(|c| c.edge) {
        let point = |role: &str| {
            e.geometry
                .and_then(|g| {
                    g.children()
                        .find(|p| p.has_tag_name("mxPoint") && p.attribute("as") == Some(role))
                })
                .map(|p| {
                    let (ox, oy) = origin(&e.id);
                    (ox + num(p, "x"), oy + num(p, "y"))
                })
        };
        let glued = e.source.is_some() && e.target.is_some();
        let a = e
            .source
            .clone()
            .or_else(|| point("sourcePoint").and_then(|(x, y)| touching(x, y)));
        let b = e
            .target
            .clone()
            .or_else(|| point("targetPoint").and_then(|(x, y)| touching(x, y)));
        let (Some(a), Some(b)) = (a, b) else {
            loose += 1;
            continue;
        };
        if a == b || !boxes.contains_key(a.as_str()) || !boxes.contains_key(b.as_str()) {
            loose += 1;
            continue;
        }
        let (ox, oy) = origin(&e.id);
        let waypoints = e
            .geometry
            .and_then(|g| {
                g.children()
                    .find(|c| c.has_tag_name("Array") && c.attribute("as") == Some("points"))
            })
            .map(|arr| {
                arr.children()
                    .filter(|p| p.has_tag_name("mxPoint"))
                    .map(|p| {
                        [
                            (ox + num(p, "x")) / PX_PER_INCH,
                            -(oy + num(p, "y")) / PX_PER_INCH,
                        ]
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (sp, tp) = crate::visio_import::split_port_pair(&e.label)
            .or_else(|| {
                (ours || e.style.contains_key("corelensPorts"))
                    .then(|| own_pair(&e.label))
                    .flatten()
            })
            .unwrap_or_default();
        of_line.insert(e.id.as_str(), links.len());
        links.push(ImportedLink {
            source: a,
            target: b,
            label: if sp.is_empty() {
                e.label.clone()
            } else {
                String::new()
            },
            source_port: sp,
            target_port: tp,
            glued,
            color: e
                .style
                .get("strokeColor")
                .filter(|c| c.starts_with('#'))
                .map(|c| crate::visio_import::line_colour(c))
                .unwrap_or_default(),
            waypoints,
        });
    }
    // What is written beside a line is kept by draw.io as a label of its
    // own, a child of the line, placed along it: -1 is the line's start and
    // 1 its end. At an end it is that end's port, and anywhere else the
    // line's label. Such text was passed over as a caption, so a link whose
    // label or port was written this way arrived without it.
    for c in cells
        .iter()
        .filter(|c| c.style.contains_key("edgeLabel") && !c.label.trim().is_empty())
    {
        let Some(link) = of_line
            .get(c.parent.as_str())
            .and_then(|i| links.get_mut(*i))
        else {
            continue;
        };
        let along = c.geometry.map(|g| num(g, "x")).unwrap_or(0.0);
        let text = c.label.trim().to_string();
        let place = if along <= -0.5 {
            &mut link.source_port
        } else if along >= 0.5 {
            &mut link.target_port
        } else {
            &mut link.label
        };
        if place.is_empty() {
            *place = text;
        }
    }
    if loose > 0 {
        warnings.push(format!(
            "{name}: {loose} line{} not joined to two shapes were left out — a line that ends on another line, as a bus is often drawn, joins no device.",
            if loose == 1 { "" } else { "s" }
        ));
    }

    let ends: std::collections::HashSet<&str> = links
        .iter()
        .flat_map(|l| [l.source.as_str(), l.target.as_str()])
        .collect();
    let mut devices = Vec::new();
    let mut skipped = 0;
    for c in cells.iter().filter(|c| c.vertex) {
        let Some(&(x, y, w, h)) = boxes.get(c.id.as_str()) else {
            continue;
        };
        let is_device = ends.contains(c.id.as_str())
            || (has_shape(c) && !is_text(c) && !c.style.contains_key("container"))
            || kind_of(c).is_some_and(|k| k != "zone" && k != "text");
        if !is_device {
            // What is written beside a line went to that line.
            let beside =
                c.style.contains_key("edgeLabel") && of_line.contains_key(c.parent.as_str());
            if !beside && (!c.label.is_empty() || has_shape(c)) {
                skipped += 1;
            }
            continue;
        }
        let shape = c.style.get("shape").cloned().unwrap_or_default();
        let readable_shape = shape.rsplit('.').next().unwrap_or("").replace('_', " ");
        let name = name_without_address(&c.label);
        let bits = c
            .style
            .get("fontStyle")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        let style = TextStyle {
            bold: bits & 1 != 0,
            italic: bits & 2 != 0,
            size: c
                .style
                .get("fontSize")
                .and_then(|v| v.parse::<f64>().ok())
                .map(|px| px * 0.75),
            color: c
                .style
                .get("fontColor")
                .filter(|v| v.starts_with('#'))
                .map(|v| crate::visio_import::line_colour(v))
                .unwrap_or_default(),
            align: c
                .style
                .get("align")
                .filter(|a| ["left", "center", "right"].contains(&a.as_str()))
                .cloned()
                .unwrap_or_default(),
        };
        devices.push(ImportedDevice {
            id: c.id.clone(),
            label: if name.is_empty() {
                readable_shape.clone()
            } else {
                name
            },
            addresses: addresses_in(&c.label),
            device_type: kind_of(c)
                .unwrap_or_else(|| device_type_for_shape(&shape, &c.label))
                .to_string(),
            // The stencil's name says what was drawn; where the kind is
            // written it adds nothing.
            model: if kind_of(c).is_some() {
                String::new()
            } else {
                readable_shape
            },
            properties: HashMap::new(),
            x: (x + w / 2.0) / PX_PER_INCH,
            y: -(y + h / 2.0) / PX_PER_INCH,
            width: w / PX_PER_INCH,
            height: h / PX_PER_INCH,
            label_style: (style != TextStyle::default()).then_some(style),
        });
    }
    warnings.extend(left_out(name, skipped));
    Ok((
        ImportedPage {
            name: name.to_string(),
            devices,
            links,
        },
        warnings,
    ))
}

/// A whole `.drawio` file, every page.
pub fn import_drawio(text: &str) -> Result<VisioImport, String> {
    let doc =
        roxmltree::Document::parse(text).map_err(|e| format!("This is not a draw.io file: {e}"))?;
    let root = doc.root_element();
    let ours = root.attribute("host") == Some("Corelens");
    let mut pages = Vec::new();
    let mut warnings = Vec::new();
    let diagrams: Vec<_> = if root.has_tag_name("mxfile") {
        root.children()
            .filter(|n| n.has_tag_name("diagram"))
            .collect()
    } else if root.has_tag_name("mxGraphModel") {
        let (page, w) = read_page(text, "Page-1", false)?;
        return Ok(VisioImport {
            pages: vec![page],
            warnings: w,
        });
    } else {
        return Err(format!(
            "This is XML, but not a draw.io drawing (it starts with <{}>).",
            root.tag_name().name()
        ));
    };
    let mut room = MAX_UNPACKED;
    for (i, d) in diagrams.iter().enumerate() {
        let name = d
            .attribute("name")
            .map(str::to_string)
            .unwrap_or_else(|| format!("Page-{}", i + 1));
        let result = match d.children().find(|n| n.has_tag_name("mxGraphModel")) {
            Some(model) => read_page(&text[model.range()], &name, ours),
            None => inflate_page(d.text().unwrap_or_default(), &mut room)
                .and_then(|xml| read_page(&xml, &name, ours)),
        };
        match result {
            Ok((page, w)) => {
                pages.push(page);
                warnings.extend(w);
            }
            Err(e) => warnings.push(format!("{name} could not be read: {e}")),
        }
    }
    if pages.is_empty() {
        return Err(warnings
            .first()
            .cloned()
            .unwrap_or_else(|| "The file has no pages.".into()));
    }
    Ok(VisioImport { pages, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page in the shapes draw.io writes, with invented names: a glued
    /// link, a loose one whose ends sit on two devices, a bend, a rack with a
    /// server inside it, an HTML label, a zone and a caption.
    const PAGE: &str = r##"<mxGraphModel dx="1927" dy="1028" grid="1" gridSize="10" page="1" pageWidth="827" pageHeight="1169"><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="zone" value="Server room" style="whiteSpace=wrap;html=1;fillColor=#d5e8d4;strokeColor=none;verticalAlign=top;" parent="1" vertex="1"><mxGeometry x="0" y="0" width="800" height="600" as="geometry"/></mxCell>
<mxCell id="rtr" value="EDGE-RTR1&lt;br&gt;192.0.2.1" style="verticalLabelPosition=bottom;html=1;verticalAlign=top;shape=mxgraph.cisco.routers.router;fontStyle=1;fontSize=16;fontColor=#FF0000;" parent="1" vertex="1"><mxGeometry x="100" y="100" width="60" height="40" as="geometry"/></mxCell>
<mxCell id="sw" value="CORE-SW1" style="shape=mxgraph.cisco.switches.layer_3_switch;html=1;" parent="1" vertex="1"><mxGeometry x="400" y="100" width="60" height="40" as="geometry"/></mxCell>
<mxCell id="rack" value="" style="shape=mxgraph.rackGeneral.container;container=1;collapsible=0;" parent="1" vertex="1"><mxGeometry x="400" y="300" width="210" height="380" as="geometry"/></mxCell>
<mxCell id="srv" value="Mail server" style="shape=mxgraph.rack.ibm.ibm_x3550_m4;html=1;" parent="rack" vertex="1"><mxGeometry x="33" y="61" width="168" height="20" as="geometry"/></mxCell>
<mxCell id="cap" value="eth0:&lt;br&gt;xx.xxx" style="text;html=1;strokeColor=none;" parent="1" vertex="1"><mxGeometry x="200" y="200" width="40" height="20" as="geometry"/></mxCell>
<mxCell id="e1" value="Gi0/0 &lt;&gt; Gi1/0/1" style="endArrow=none;html=1;strokeColor=#0070C0;" parent="1" source="rtr" target="sw" edge="1"><mxGeometry relative="1" as="geometry"><Array as="points"><mxPoint x="130" y="60"/><mxPoint x="430" y="60"/></Array></mxGeometry></mxCell>
<mxCell id="e2" value="" style="endArrow=none;html=1;" parent="1" edge="1"><mxGeometry width="50" height="50" relative="1" as="geometry"><mxPoint x="430" y="145" as="sourcePoint"/><mxPoint x="520" y="365" as="targetPoint"/></mxGeometry></mxCell>
<mxCell id="e3" value="" style="endArrow=none;html=1;" parent="1" edge="1"><mxGeometry relative="1" as="geometry"><mxPoint x="700" y="700" as="sourcePoint"/><mxPoint x="750" y="750" as="targetPoint"/></mxGeometry></mxCell>
</root></mxGraphModel>"##;

    fn compressed(xml: &str) -> String {
        use base64::Engine;
        use std::io::Write;
        let encoded: String = xml
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(encoded.as_bytes()).unwrap();
        base64::engine::general_purpose::STANDARD.encode(z.finish().unwrap())
    }

    /// A page that unpacks past what is left of the file's allowance is
    /// refused, and one within it takes its share.
    #[test]
    fn a_page_takes_no_more_than_is_left_of_the_files_allowance() {
        let packed = compressed(&"a".repeat(1000));
        let mut room = 1500;
        assert_eq!(inflate_page(&packed, &mut room).unwrap().len(), 1000);
        assert_eq!(room, 500);
        assert!(inflate_page(&packed, &mut room).is_err());
        assert_eq!(room, 500);
    }

    #[test]
    fn a_page_reads_as_devices_and_links() {
        let file = format!(
            r#"<mxfile host="app.diagrams.net" version="24.8.3"><diagram name="Core" id="a">{PAGE}</diagram><diagram name="Copy" id="b">{}</diagram></mxfile>"#,
            compressed(PAGE)
        );
        let r = import_drawio(&file).unwrap();
        assert_eq!(r.pages.len(), 2, "{:?}", r.warnings);
        assert_eq!(
            r.pages[0],
            r.pages[1].clone().tap_name("Core"),
            "a compressed page reads the same as a plain one"
        );
        let p = &r.pages[0];

        let rtr = p.devices.iter().find(|d| d.id == "rtr").unwrap();
        assert_eq!(
            (rtr.label.as_str(), rtr.device_type.as_str()),
            ("EDGE-RTR1", "router")
        );
        assert_eq!(rtr.addresses, vec!["192.0.2.1"]);
        assert_eq!(
            rtr.label_style
                .as_ref()
                .map(|s| (s.bold, s.size, s.color.as_str())),
            Some((true, Some(12.0), "#ff0000"))
        );
        assert!(
            (rtr.x - 130.0 / 96.0).abs() < 1e-9 && (rtr.y + 120.0 / 96.0).abs() < 1e-9,
            "centre, in inches, y up"
        );
        assert_eq!(
            p.devices.iter().find(|d| d.id == "sw").unwrap().device_type,
            "l3-switch"
        );
        let srv = p.devices.iter().find(|d| d.id == "srv").unwrap();
        assert!(
            (srv.x - (400.0 + 33.0 + 84.0) / 96.0).abs() < 1e-9,
            "inside the rack, offset by it"
        );
        assert_eq!(srv.device_type, "server");
        assert!(
            !p.devices.iter().any(|d| d.id == "zone" || d.id == "cap"),
            "a zone and a caption are not devices"
        );

        let glued = p.links.iter().find(|l| l.glued).unwrap();
        assert_eq!(
            (
                glued.source_port.as_str(),
                glued.target_port.as_str(),
                glued.color.as_str()
            ),
            ("Gi0/0", "Gi1/0/1", "#0070c0")
        );
        assert_eq!(
            glued.waypoints,
            vec![[130.0 / 96.0, -60.0 / 96.0], [430.0 / 96.0, -60.0 / 96.0]]
        );
        let loose = p.links.iter().find(|l| !l.glued).unwrap();
        assert_eq!(
            (loose.source.as_str(), loose.target.as_str()),
            ("sw", "srv"),
            "a loose line joins what its ends touch — the server, not the rack round it"
        );
        assert!(
            r.warnings.iter().any(|w| w.contains("1 line not joined")),
            "{:?}",
            r.warnings
        );
        assert!(
            r.warnings.iter().any(|w| w.contains("not devices")),
            "{:?}",
            r.warnings
        );
    }

    /// Text written beside a line is the line's: a label along it, a port
    /// at an end. draw.io keeps it as a cell of its own, and it was passed
    /// over as a caption. Corelens writes its own export this way too, so
    /// its label came back missing.
    #[test]
    fn what_is_written_beside_a_line_is_its_label_and_its_ports() {
        let page = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="a" value="FW1" style="shape=mxgraph.networks.firewall;" parent="1" vertex="1"><mxGeometry x="0" y="0" width="60" height="60" as="geometry"/></mxCell>
            <mxCell id="b" value="SW1" style="shape=mxgraph.networks.switch;" parent="1" vertex="1"><mxGeometry x="300" y="0" width="60" height="60" as="geometry"/></mxCell>
            <mxCell id="e1" value="port1 &lt;&gt; Gi1/0/48" style="endArrow=none;" parent="1" source="a" target="b" edge="1"><mxGeometry relative="1" as="geometry"/></mxCell>
            <mxCell id="e1-label" value="Trunk VLAN 10,20,30" style="edgeLabel;html=0;" parent="e1" vertex="1" connectable="0"><mxGeometry relative="1" as="geometry"><mxPoint y="14" as="offset"/></mxGeometry></mxCell>
            <mxCell id="e2" value="" style="endArrow=none;" parent="1" source="a" target="b" edge="1"><mxGeometry relative="1" as="geometry"/></mxCell>
            <mxCell id="e2-from" value="Gi1/0/1" style="edgeLabel;html=0;" parent="e2" vertex="1" connectable="0"><mxGeometry x="-0.8" relative="1" as="geometry"><mxPoint as="offset"/></mxGeometry></mxCell>
            <mxCell id="e2-mid" value="PoE" style="edgeLabel;html=0;" parent="e2" vertex="1" connectable="0"><mxGeometry relative="1" as="geometry"><mxPoint as="offset"/></mxGeometry></mxCell>
            <mxCell id="e2-to" value="uplink" style="edgeLabel;html=0;" parent="e2" vertex="1" connectable="0"><mxGeometry x="0.9" relative="1" as="geometry"><mxPoint as="offset"/></mxGeometry></mxCell>
            </root></mxGraphModel>"#;
        let r = import_drawio(&format!(
            r#"<mxfile><diagram name="P" id="p">{page}</diagram></mxfile>"#
        ))
        .unwrap();
        let links = &r.pages[0].links;
        assert_eq!(links.len(), 2, "{:?}", r.warnings);
        assert_eq!(
            (
                links[0].source_port.as_str(),
                links[0].target_port.as_str(),
                links[0].label.as_str()
            ),
            ("port1", "Gi1/0/48", "Trunk VLAN 10,20,30")
        );
        assert_eq!(
            (
                links[1].source_port.as_str(),
                links[1].target_port.as_str(),
                links[1].label.as_str()
            ),
            ("Gi1/0/1", "uplink", "PoE")
        );
        assert_eq!(
            r.pages[0].devices.len(),
            2,
            "what is written beside a line is not a device"
        );
    }

    /// A file Corelens wrote says what each device is and which two texts are
    /// ports, whatever they look like, and both come back; saved again by
    /// draw.io, which keeps the styles and writes its own name in the head,
    /// it says so still. What is written beside a line is not among what was
    /// left out.
    #[test]
    fn a_file_corelens_wrote_comes_back_as_it_was() {
        let page = r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="z" value="Rack row" style="rounded=0;dashed=1;corelensType=zone;" parent="1" vertex="1"><mxGeometry x="0" y="0" width="600" height="300" as="geometry"/></mxCell>
            <mxCell id="a" value="CORE-1" style="shape=mxgraph.networks.switch;corelensType=core-switch;" parent="1" vertex="1"><mxGeometry x="0" y="0" width="60" height="60" as="geometry"/></mxCell>
            <mxCell id="b" value="ESX-1" style="shape=mxgraph.networks.server;corelensType=vm-host;" parent="1" vertex="1"><mxGeometry x="300" y="0" width="60" height="60" as="geometry"/></mxCell>
            <mxCell id="v" value="TUNNEL" style="rounded=1;dashed=1;corelensType=vpn;" parent="1" vertex="1"><mxGeometry x="500" y="0" width="60" height="60" as="geometry"/></mxCell>
            <mxCell id="n" value="ODD" style="shape=mxgraph.networks.router;corelensType=not-a-kind;" parent="1" vertex="1"><mxGeometry x="700" y="0" width="60" height="60" as="geometry"/></mxCell>
            <mxCell id="e1" value="vmnic0 &lt;&gt; Te1/0/10" style="endArrow=none;PORTS" parent="1" source="b" target="a" edge="1"><mxGeometry relative="1" as="geometry"/></mxCell>
            <mxCell id="e1-label" value="Storage" style="edgeLabel;html=0;" parent="e1" vertex="1" connectable="0"><mxGeometry relative="1" as="geometry"/></mxCell>
            <mxCell id="e2" value="ha1 &lt;&gt; ha1" style="endArrow=none;PORTS" parent="1" source="a" target="b" edge="1"><mxGeometry relative="1" as="geometry"/></mxCell>
            </root></mxGraphModel>"#;
        let read = |host: &str, ports: &str| {
            let page = page.replace("PORTS", ports);
            import_drawio(&format!(
                r#"<mxfile host="{host}"><diagram name="P" id="p">{page}</diagram></mxfile>"#
            ))
            .unwrap()
        };
        for (host, ports) in [("app.diagrams.net", "corelensPorts=1;"), ("Corelens", "")] {
            let r = read(host, ports);
            let kinds: Vec<_> = r.pages[0]
                .devices
                .iter()
                .map(|d| (d.label.as_str(), d.device_type.as_str(), d.model.as_str()))
                .collect();
            assert_eq!(
                kinds,
                [
                    ("CORE-1", "core-switch", ""),
                    ("ESX-1", "vm-host", ""),
                    ("TUNNEL", "vpn", ""),
                    ("ODD", "router", "router"),
                ]
            );
            let links: Vec<_> = r.pages[0]
                .links
                .iter()
                .map(|l| {
                    (
                        l.source_port.as_str(),
                        l.target_port.as_str(),
                        l.label.as_str(),
                    )
                })
                .collect();
            assert_eq!(
                links,
                [("vmnic0", "Te1/0/10", "Storage"), ("ha1", "ha1", "")]
            );
            assert_eq!(
                r.warnings,
                ["P: 1 area, caption or other shape that is not a device was left out."]
            );
        }
        // Anybody else's text of that shape is a label, as it was.
        assert_eq!(
            read("app.diagrams.net", "").pages[0].links[1].label,
            "ha1 <> ha1"
        );
    }

    /// A real drawing: `CV_DRAWIO=file.drawio cargo test -p corelens-formats
    /// real_drawio -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_real_drawio_when_given_one() {
        let text = std::fs::read_to_string(std::env::var("CV_DRAWIO").expect("CV_DRAWIO")).unwrap();
        let r = import_drawio(&text).unwrap();
        for p in &r.pages {
            println!(
                "page {}: {} devices, {} links ({} glued)",
                p.name,
                p.devices.len(),
                p.links.len(),
                p.links.iter().filter(|l| l.glued).count()
            );
            for d in p.devices.iter().take(6) {
                println!("  {} [{}] {:?}", d.label, d.device_type, d.addresses);
            }
        }
        println!("warnings: {:?}", r.warnings);
    }

    #[test]
    fn other_files_are_named_for_what_they_are() {
        assert!(import_drawio("<nmaprun/>")
            .unwrap_err()
            .contains("not a draw.io"));
        assert!(import_drawio("not xml")
            .unwrap_err()
            .contains("not a draw.io"));
        // As an attribute arrives once the XML reader has decoded it.
        assert_eq!(
            plain_label("Enterprise&nbsp;<div>Location</div>"),
            "Enterprise Location"
        );
        assert_eq!(plain_label("Gi0/0 <> Gi1/0/1"), "Gi0/0 <> Gi1/0/1");
        assert_eq!(percent_decode("a%20b%C3%A9"), "a bé");
    }

    trait TapName {
        fn tap_name(self, name: &str) -> Self;
    }
    impl TapName for ImportedPage {
        fn tap_name(mut self, name: &str) -> Self {
            self.name = name.to_string();
            self
        }
    }
}
