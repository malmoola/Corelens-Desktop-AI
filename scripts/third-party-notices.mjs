// The notices that have to ship with an installer (corrected).
//
// Corelens's own licence is a commercial end-user licence, all rights
// reserved. That changes nothing about the components it is built on. MIT says
// "the above copyright notice and this permission notice shall be included in
// all copies"; Apache-2.0 §4 says the same in more words. A *list of package
// names is not enough* — the licence text itself has to travel with the binary,
// which is what this collects.
//
//     node scripts/third-party-notices.mjs
//
// It walks the two real dependency trees, reads each component's own licence
// file off disk, groups identical texts so the result is readable, and writes
// THIRD-PARTY-NOTICES.md. That file is listed in tauri.conf.json under
// `bundle.resources`, so it is installed beside the application.
//
// Development-only packages are left out on purpose: the test runner and the
// dev server never reach an installer, so their notices do not have to.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { gate } from "./licence-gate.mjs";

// Which licences stop a component shipping is scripts/licence-gate.mjs,
// which has its own tests: strong copyleft with no permissive option,
// non-commercial or source-available terms, or no licence found at all.
/** File-level copyleft: fine to link, but the source must be pointed at. */
const FILE_COPYLEFT = /\bMPL-2\.0\b/i;
/** The Eclipse Public License 2.0, the other file-level copyleft licence a
 *  component is used under (elkjs offers it beside the GPL). The gate lets
 *  no other version of the EPL through. */
const ECLIPSE = /\b(?:EPL-2\.0|Eclipse Public Licen[cs]e(?:\s*[-,]?\s*v(?:ersion)?\s*|\s+)2(?:\.0)?)(?![\d.])/i;

const LICENCE_FILE = /^(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)([-.].*)?$/i;

const licenceOf = (pkg) => {
  if (typeof pkg.license === "string") return pkg.license;
  if (pkg.license?.type) return pkg.license.type;
  if (Array.isArray(pkg.licenses)) return pkg.licenses.map((l) => l.type ?? l).join(" OR ");
  return "";
};

/** Every licence-ish file in a directory, as text. */
function textsIn(dir) {
  if (!dir || !existsSync(dir)) return [];
  const out = [];
  for (const name of readdirSync(dir)) {
    if (!LICENCE_FILE.test(name)) continue;
    const full = join(dir, name);
    try {
      if (!statSync(full).isFile()) continue;
      const body = readFileSync(full, "utf8").trim();
      if (body) out.push(body);
    } catch {
      // Unreadable is the same as absent for our purposes.
    }
  }
  return out;
}

// ---------------------------------------------------------------- JavaScript

/** Every name@version in the production tree: two versions of one package
 *  (zustand 5 for the app's own store, zustand 4 inside React Flow) are two
 *  components, each with its own notice. */
function productionNames() {
  const out = new Set();
  const walk = (node) => {
    for (const [name, dep] of Object.entries(node.dependencies ?? {})) {
      if (dep.version) out.add(`${name}@${dep.version}`);
      walk(dep);
    }
  };
  walk(JSON.parse(execFileSync("npm", ["ls", "--omit=dev", "--all", "--json"], {
    maxBuffer: 64 * 1024 * 1024, encoding: "utf8",
  })));
  return out;
}

function installed(dir, found = new Map()) {
  if (!existsSync(dir)) return found;
  for (const name of readdirSync(dir)) {
    if (name === ".bin" || name === ".package-lock.json") continue;
    const full = join(dir, name);
    if (name.startsWith("@")) {
      installed(full, found);
      continue;
    }
    const manifest = join(full, "package.json");
    if (existsSync(manifest)) {
      try {
        const pkg = JSON.parse(readFileSync(manifest, "utf8"));
        const key = `${pkg.name}@${pkg.version}`;
        if (pkg.name && !found.has(key)) found.set(key, { pkg, dir: full });
      } catch {
        // A package with an unreadable manifest is not one we can credit.
      }
    }
    installed(join(full, "node_modules"), found);
  }
  return found;
}

const wanted = productionNames();
const manifests = installed("node_modules");
const npm = [...wanted]
  .map((key) => manifests.get(key))
  .filter(Boolean)
  .map(({ pkg, dir }) => ({
    name: pkg.name,
    version: pkg.version,
    declared: licenceOf(pkg),
    licence: licenceOf(pkg) || "see the text below",
    url: pkg.homepage ?? (typeof pkg.repository === "string" ? pkg.repository : pkg.repository?.url) ?? "",
    texts: textsIn(dir),
  }))
  .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
for (const key of wanted) {
  if (!manifests.has(key)) {
    console.error(`${key} is in the production tree but not installed under node_modules; run npm ci first.`);
    process.exit(1);
  }
}

// Vite is a build tool, but the bundle carries a few lines of its own: the
// helper that preloads a lazily loaded chunk's dependencies. Vite's own MIT
// notice is credited for it (the first part of its LICENSE.md, before the
// licences of the dependencies Vite bundles into itself, which do not reach
// the application).
{
  const pkg = JSON.parse(readFileSync("node_modules/vite/package.json", "utf8"));
  const own = readFileSync("node_modules/vite/LICENSE.md", "utf8").split(/^# Licenses of bundled dependencies/m)[0].replace(/^# Vite core license\s*/, "").trim();
  npm.push({ name: "vite (module preload helper)", version: pkg.version, licence: "MIT", url: "https://vite.dev", texts: [own] });
  npm.sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
}

// ---------------------------------------------------------------------- Rust

// Notices for third-party material inside a crate that the crate's own
// licence does not cover, printed with the crate's licence texts.
//
// pdf-extract compiles in Adobe's data: the metrics of the 14 standard PDF
// fonts (src/core_fonts.rs, generated from Adobe's Core 14 AFM files, whose
// notice asks to travel with them) and glyph names from the Adobe Glyph List
// (src/glyphnames.rs, BSD-3-Clause, which asks for its notice in the
// documentation of a binary).
const EXTRA_NOTICES = {
  "pdf-extract": [
    `Adobe Font Metrics for the PDF Core 14 fonts

The font metrics in pdf-extract (src/core_fonts.rs) are generated from
Adobe's Core 14 AFM files: Copyright (c) 1985-1997 Adobe Systems
Incorporated. All Rights Reserved. They are reproduced here in a modified
form: the metrics only, converted into Rust tables by pdf-extract.

The notice that accompanies the AFM files (MustRead.html):

   This file and the 14 PostScript(R) AFM files it accompanies may be
   used, copied, and distributed for any purpose and without charge,
   with or without modification, provided that all copyright notices are
   retained; that the AFM files are not distributed without this file;
   that all modifications to this file or any of the AFM files are
   prominently noted in the modified file(s); and that this paragraph is
   not modified. Adobe Systems has no responsibility or obligation to
   support the use of the AFM files.`,
    `Adobe Glyph List (used by pdf-extract, src/glyphnames.rs)

Copyright 2002-2019 Adobe (http://www.adobe.com/).

Redistribution and use in source and binary forms, with or
without modification, are permitted provided that the
following conditions are met:

Redistributions of source code must retain the above
copyright notice, this list of conditions and the following
disclaimer.

Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following
disclaimer in the documentation and/or other materials
provided with the distribution.

Neither the name of Adobe nor the names of its contributors
may be used to endorse or promote products derived from this
software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND
CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES,
INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR
OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.`,
  ],
};

const meta = JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--all-features"], {
  cwd: "src-tauri", maxBuffer: 256 * 1024 * 1024, encoding: "utf8",
}));
const ownCrates = new Set(meta.workspace_members.map((id) => id.split(/[ #]/)[0].split("/").pop()));
// Only what the executable links: the crates reachable from the workspace
// over normal dependencies. Dev-dependencies (test harnesses) and build
// dependencies never reach an installer, so the heading no longer counts
// them (the Icebox note of 2026-09-29).
const byId = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const shipped = new Set();
const queue = [...meta.workspace_members];
while (queue.length) {
  const id = queue.pop();
  if (shipped.has(id)) continue;
  shipped.add(id);
  for (const d of byId.get(id)?.deps ?? []) {
    if (d.dep_kinds.some((k) => k.kind === null)) queue.push(d.pkg);
  }
}
const crates = meta.packages
  .filter((p) => shipped.has(p.id) && !ownCrates.has(p.name) && !p.license?.startsWith("LicenseRef-Ritaj"))
  .map((p) => ({
    name: p.name,
    version: p.version,
    declared: p.license ?? "",
    licence: p.license ?? "see the text below",
    url: p.repository ?? "",
    // `manifest_path` points into the registry checkout, where the crate's own
    // licence files sit beside Cargo.toml.
    texts: textsIn(p.manifest_path.replace(/[/\\]Cargo\.toml$/, "")),
    extra: EXTRA_NOTICES[p.name] ?? [],
    authors: p.authors ?? [],
    // A crate built from a copy under vendor/ carries changes of ours; each
    // changed file is marked in it, and the notices say it was modified.
    modified: /[/\\]vendor[/\\]/.test(p.manifest_path),
  }))
  .filter((p, i, all) => all.findIndex((x) => x.name === p.name && x.version === p.version) === i)
  .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));

// ------------------------------------------------------------- vendored data
//
// Not a package in either tree: data copied into resources/ and shipped
// beside the application, or compiled into it. ntc-templates' templates and
// test fixtures (Apache-2.0), the session behaviour read from scrapli and
// netmiko (MIT), and netutils' table of Cisco interface names (Apache-2.0)
// — their licence texts are kept next to the data.

const vendored = [
  { name: "ntc-templates (templates, index, tests)", version: "9.3.0", licence: "Apache-2.0",
    url: "https://github.com/networktocode/ntc-templates", texts: textsIn("resources/templates").filter((t) => /Apache License/.test(t)) },
  { name: "scrapli / scrapli_community (session data)", version: "2026.02.20 / 2025.01.30", licence: "MIT",
    url: "https://github.com/carlmontanari/scrapli", texts: [readFileSync("resources/catalog/LICENSE-scrapli", "utf8").trim()] },
  { name: "netmiko (session data)", version: "4.8.0", licence: "MIT",
    url: "https://github.com/ktbyers/netmiko", texts: [readFileSync("resources/catalog/LICENSE-netmiko", "utf8").trim()] },
  { name: "netutils (interface name table)", version: "1.19", licence: "Apache-2.0",
    url: "https://github.com/networktocode/netutils", texts: [readFileSync("crates/corelens-topology/src/ifname/LICENSE-netutils", "utf8").trim()] },
];

// The known-issue check's dataset (resources/diagnose/advisories.yaml,
// compiled into the executable) is taken from public CVE records, whose
// licence asks that MITRE's copyright designation and the licence itself
// travel with every copy; a few fixed releases come from NVD.
const VULNERABILITY_DATA = `## Vulnerability data

The known-issue check in Diagnose network carries a small dataset of
published vulnerabilities (\`resources/diagnose/advisories.yaml\`, compiled
into the application). Its facts are taken from the CVE® records at
https://www.cve.org, published by the vendors as CVE Numbering Authorities,
and are restated in Corelens's own words. Where a CVE record names no fixed
release, the fix is taken from the same CVE's entry in the National
Vulnerability Database (https://nvd.nist.gov). Each entry links to the
vendor's own advisory; no text is taken from it.

Copyright © 1999-2026, The MITRE Corporation. CVE is a trademark and the
CVE logo is a registered trademark of The MITRE Corporation.

The CVE terms of use (https://www.cve.org/Legal/TermsOfUse):

\`\`\`
CVE Usage: MITRE hereby grants you a perpetual, worldwide, non-exclusive,
no-charge, royalty-free, irrevocable copyright license to reproduce,
prepare derivative works of, publicly display, publicly perform,
sublicense, and distribute Common Vulnerabilities and Exposures (CVE®).
Any copy you make for such purposes is authorized provided that you
reproduce MITRE's copyright designation and this license in any such copy.

Disclaimers: ALL DOCUMENTS AND THE INFORMATION CONTAINED THEREIN PROVIDED
BY MITRE ARE PROVIDED ON AN "AS IS" BASIS AND THE CONTRIBUTOR, THE
ORGANIZATION HE/SHE REPRESENTS OR IS SPONSORED BY (IF ANY), THE MITRE
CORPORATION, ITS BOARD OF TRUSTEES, OFFICERS, AGENTS, AND EMPLOYEES,
DISCLAIM ALL WARRANTIES, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO
ANY WARRANTY THAT THE USE OF THE INFORMATION THEREIN WILL NOT INFRINGE ANY
RIGHTS OR ANY IMPLIED WARRANTIES OF MERCHANTABILITY OR FITNESS FOR A
PARTICULAR PURPOSE.
\`\`\`

This product uses data from the NVD API but is not endorsed or certified by
the NVD.
`;

// The collector sidecar the Windows installer carries — CPython and
// the pinned wheels. Their licence texts are kept in sidecar/licenses/,
// collected from the wheels themselves; index.json says which is which.
const sidecarIndex = JSON.parse(readFileSync("sidecar/licenses/index.json", "utf8"));
const sidecar = sidecarIndex.map((e) => ({
  name: `${e.name} (collector sidecar)`,
  version: e.version,
  licence: e.licence,
  url: e.url,
  texts: e.files.map((f) => readFileSync(`sidecar/licenses/${f}`, "utf8").trim()),
  where: (e.platforms ?? []).map((p) => ({ windows: "Windows", macos: "Mac" })[p] ?? p).join(", "),
}));
for (const e of sidecar) {
  if (!e.where) {
    console.error(`sidecar/licenses/index.json: ${e.name} does not say which installers carry it (platforms).`);
    process.exit(1);
  }
}
// libvisio's converter, which the Windows installer carries in its `visio`
// folder (scripts/windows-libvisio.mjs lays it from the packages pinned in
// scripts/visio/packages.json). Each package says its licence, where its
// exact source is, and which licence texts in scripts/visio/licenses/ are
// its own.
const visioIndex = JSON.parse(readFileSync("scripts/visio/packages.json", "utf8"));
const visio = visioIndex.packages.map((p) => ({
  name: `${p.name} (Visio converter)`,
  version: p.version,
  licence: p.licence,
  url: p.url,
  source: p.source,
  files: p.take.map((t) => t.split("/").pop()),
  texts: p.licenceFiles.map((f) => readFileSync(`scripts/visio/licenses/${f}`, "utf8").trim()),
}));
for (const c of visio) {
  if (!/^https:\/\//.test(c.source ?? "")) {
    console.error(`scripts/visio/packages.json: ${c.name} does not say where its source is.`);
    process.exit(1);
  }
  if (c.texts.length === 0) {
    console.error(`scripts/visio/packages.json: ${c.name} names no licence text.`);
    process.exit(1);
  }
}

/** LGPL: a library a proprietary program may use, provided the user can
 *  replace it with a modified version and its source is offered. */
const LESSER = /\bLGPL/i;
const lgplOnly = (c) => LESSER.test(c.licence) && !/ OR /i.test(c.licence);

// -------------------------------------------------------------------- checks

const all = [...npm, ...crates, ...vendored, ...sidecar, ...visio];
const { failures, choices } = gate(all.map((c) => ({ ...c, licence: c.declared ?? c.licence, texts: [...c.texts, ...(c.extra ?? [])] })));
if (failures.length) {
  console.error("Components a build sold under Corelens's own licence cannot ship:");
  for (const f of failures) console.error(`  ${f.name} ${f.version} — ${f.why}`);
  process.exit(1);
}
// resources/templates/NOTICE sends the reader here for the full Apache
// License 2.0, since ntc-templates' own LICENSE is only its header.
if (!all.some((c) => c.texts.some((t) => /Apache License\s+Version 2\.0/.test(t) && /TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION/.test(t)))) {
  console.error("No component carries the full Apache License 2.0 text, which resources/templates/NOTICE points to.");
  process.exit(1);
}
const fileCopyleft = all.filter((c) => FILE_COPYLEFT.test(c.licence));
// Used under the EPL-2.0: offering it, and not used under another licence
// it offers beside it.
const eclipse = all.filter((c) => {
  if (!ECLIPSE.test(c.licence)) return false;
  const choice = choices.find((x) => x.name === c.name && x.version === c.version);
  return !choice || ECLIPSE.test(choice.taken);
});
/** How each EPL component reaches the application, as the build does it. */
const ECLIPSE_HOW = {
  elkjs: "The Eclipse Layout Kernel compiled to JavaScript. The layout worker `elk-worker.min.js` is installed as a file of its own, unmodified, as published. The small interface that starts it (`elk-api.js`) is bundled into a chunk of the application's script, re-minified by the build, which changes its form and not what it does",
};
/** The exact Source Code of each EPL component's version: where the files
 *  were built from, at the tag of that version. A registry's package is
 *  not it when the package holds only compiled files, as elkjs's does
 *  (elkjs 0.12.1's release notes give the ELK release it is built on). A
 *  version not recorded here stops the generator, so an upgrade cannot
 *  leave the notice pointing at the wrong source. */
const ECLIPSE_SOURCE = {
  elkjs: {
    "0.12.1": "the elkjs build at https://github.com/kieler/elkjs/tree/0.12.1, and the Eclipse Layout Kernel it compiles, release 0.12.1, at https://github.com/eclipse-elk/elk/tree/v0.12.1",
  },
};
const unsourced = eclipse.filter((c) => !ECLIPSE_SOURCE[c.name]?.[c.version]);
if (unsourced.length) {
  console.error("Refusing to write THIRD-PARTY-NOTICES.md: the exact Source Code of these EPL-2.0 components is not recorded in ECLIPSE_SOURCE:");
  for (const c of unsourced) console.error(`  ${c.name} ${c.version}`);
  process.exit(1);
}
/** Where the exact source of an MPL component's version is published: the
 *  registry's page for that version, not the head of its repository. */
const mplSource = (c) =>
  crates.includes(c) ? `https://crates.io/crates/${c.name}/${c.version}`
    : npm.includes(c) ? `https://www.npmjs.com/package/${c.name}/v/${c.version}`
    : c.source ?? c.url;
const missing = all.filter((c) => c.texts.length === 0);

/** Who holds the copyright in a crate that ships no licence file: its
 *  manifest's authors, without their e-mail addresses; failing that, the
 *  authors of another crate from the same repository; failing that, the
 *  project's authors, named by its repository. */
const holders = (c) => {
  const names = (list) => list.map((a) => a.replace(/\s*<[^>]*>?\s*$/, "").trim()).filter(Boolean);
  if (c.authors?.length) return names(c.authors).join(", ");
  const sibling = crates.find((o) => o.url && o.url === c.url && o.authors?.length);
  if (sibling) return names(sibling.authors).join(", ");
  return c.url ? `the authors of ${c.url}` : `the authors of ${c.name}`;
};

// -------------------------------------------------------------------- output

/** Identical texts are printed once, with everything that shares them. */
function grouped(rows) {
  const by = new Map();
  for (const r of rows) {
    for (const text of [...r.texts, ...(r.extra ?? [])]) {
      const key = text.replace(/\s+/g, " ").trim();
      if (!by.has(key)) by.set(key, { text, users: new Set() });
      by.get(key).users.add(`${r.name} ${r.version}`);
    }
  }
  return [...by.values()].sort((a, b) => b.users.size - a.users.size);
}

const tally = (rows) => {
  const by = new Map();
  for (const r of rows) by.set(r.licence, (by.get(r.licence) ?? 0) + 1);
  return [...by].sort((a, b) => b[1] - a[1]).map(([l, n]) => `${l} (${n})`).join(", ");
};

const table = (rows) =>
  ["| Component | Version | Licence |", "| --- | --- | --- |",
    ...rows.map((r) => `| ${r.name} | ${r.version}${r.modified ? " (modified)" : ""} | ${r.licence} |`)].join("\n");

/** The sidecar's table also says which installers carry each component. */
const sidecarTable = (rows) =>
  ["| Component | Version | Licence | Carried by |", "| --- | --- | --- | --- |",
    ...rows.map((r) => `| ${r.name} | ${r.version} | ${r.licence} | ${r.where} |`)].join("\n");

/** The Visio converter's table also says which files each is and where
 *  its source is. */
const visioTable = (rows) =>
  ["| Component | Version | Licence | Files | Source |", "| --- | --- | --- | --- | --- |",
    ...rows.map((r) => `| ${r.name} | ${r.version} | ${r.licence} | ${r.files.join(", ")} | ${r.source} |`)].join("\n");

const texts = (rows) =>
  grouped(rows)
    .map(({ text, users }) => {
      const who = [...users].sort();
      const heading = who.length === 1 ? who[0] : `${who.length} components`;
      const list = who.length === 1 ? "" : `\n${who.map((u) => `- ${u}`).join("\n")}\n`;
      return `### ${heading}\n${list}\n\`\`\`\n${text}\n\`\`\``;
    })
    .join("\n\n");

writeFileSync("THIRD-PARTY-NOTICES.md", `# Third-party notices

Corelens Desktop AI is commercial software, licensed by Ritaj LLC under the
end-user licence in \`LICENSE\`. It is built on the open-source components
listed here. Each is licensed to you under its own licence, which governs that
component and which Corelens's licence neither limits nor alters. The notices
those licences require are reproduced in full below, which is why this file is
installed alongside the application rather than only kept in the repository.

Generated from the real dependency trees by \`scripts/third-party-notices.mjs\`.
Run it again whenever dependencies change.

**No component is under a licence that prevents Corelens being distributed as
proprietary software.** A component that offers the GPL, AGPL or SSPL as one
choice beside a permissive licence is used under the permissive one, and one
that offers it beside only a weak copyleft licence is used under that one,
whose obligations are described below; each is listed below. The generator
fails rather than writes this file if a component ever offers no choice but a
strong copyleft licence. The one
exception it allows is written into the licence itself: GCC's runtime
libraries, which the Visio converter on Windows loads, are under the GPL-3.0
with the GCC Runtime Library Exception 3.1, which lets them be distributed
with a program under any terms.

${fileCopyleft.length ? `## Mozilla Public License 2.0 components

${fileCopyleft.length} component${fileCopyleft.length === 1 ? " is" : "s are"} under the MPL-2.0, which is
copyleft *per file*: combining them with a larger work under other terms is
allowed, and the MPL-covered files keep their own licence. With every copy of
the executable, the Source Code Form of those files has to be available to
its recipients, whether or not it was modified, and the recipients' rights
in that source are the MPL's, which no other licence limits or alters. Corelens uses
them unmodified, as published. The exact source of each version is at the
address below, and is also available on request from the publisher of
Corelens.

${fileCopyleft.map((c) => `- **${c.name} ${c.version}** — ${mplSource(c)}`).join("\n")}
` : ""}
${eclipse.length ? `## Eclipse Public License 2.0 components

${eclipse.length} component${eclipse.length === 1 ? " is" : "s are"} used under the Eclipse Public License 2.0, which is
copyleft for the files of the program it covers and not for a larger work
that only uses them: Corelens's own code keeps its own licence. Corelens
distributes these files in object code form, as said for each below. As the
EPL-2.0 requires, the Source Code is available: the exact Source Code of
each version is at the addresses below, and is also available on request
from the publisher of Corelens. Nothing in Corelens's
licence limits or alters the rights the EPL-2.0 gives recipients in that
Source Code, and its warranty disclaimer and limitation of liability apply to
these files as the EPL-2.0 states them.

${eclipse.map((c) => `- **${c.name} ${c.version}** — Source Code: ${ECLIPSE_SOURCE[c.name][c.version]}.${ECLIPSE_HOW[c.name] ? ` ${ECLIPSE_HOW[c.name]}.` : ""}`).join("\n")}
` : ""}
${choices.length ? `## Components offering a choice of licence

These offer a copyleft option beside another licence. Corelens uses each
under the licence named: a permissive one where one is offered, otherwise a
weak copyleft one, whose obligations are described above. Its text is
reproduced below.

${choices.map((c) => `- ${c.name} ${c.version} — ${c.licence}: used under ${c.taken}`).join("\n")}

` : ""}## JavaScript — ${npm.length} packages in the shipped bundle

${tally(npm)}

${table(npm)}

## Rust — ${crates.length} crates in the executable

${tally(crates)}

${table(crates)}
${crates.some((c) => c.modified) ? `
Modified by Ritaj LLC: ${crates.filter((c) => c.modified).map((c) => `${c.name} ${c.version}`).join(" and ")}. Each is built from
a copy of the published crate with changes of Ritaj LLC's, and every changed
file carries a notice saying so; the rest is as published, under the
crate's own licence.
` : ""}
${all.some(lgplOnly) ? `## LGPL components

${all.filter(lgplOnly).map((c) => `- **${c.name} ${c.version}** — ${c.licence}, ${c.source ?? c.url}`).join("\n")}

These are used unmodified, as published, and installed as ordinary files:
the collector's in the \`sidecar\` folder of the installation
(\`sidecar\\Lib\\site-packages\` in the installation directory on Windows,
and \`Contents/Resources/sidecar/lib/python3.12/site-packages\` inside the
application bundle on the Mac), and the Visio converter's as separate DLLs
in the \`visio\` folder of the installation directory on Windows. There
they can be replaced with a modified version without touching anything
else — which is what the LGPL asks of a program that uses a library under
it. Their source is at the addresses above, and on request from the author
of Corelens.

` : ""}## Collector sidecar — ${sidecar.length} components in the Windows installer and the Mac app

The Python collector the installers carry: on Windows, CPython's embeddable
build; on the Mac, CPython from python-build-standalone. Each carries the
libraries listed with it, and both carry the same pinned packages.

${tally(sidecar)}

${sidecarTable(sidecar)}

## Visio converter — ${visio.length} components in the Windows installer

libvisio's command-line converter, which turns Visio stencils and drawings
into icons. On Windows it is carried in the \`visio\` folder of the
installation directory: the packages below, built by the MSYS2 project
(UCRT64), used unmodified. Each one's exact source, as built, is at the
address given, and is also available on request from the publisher of
Corelens. On Linux and the Mac the converter is the system's own and is not
carried.

${tally(visio)}

${visioTable(visio)}

## Vendored data — ${vendored.length} sources under resources/

${tally(vendored)}

${table(vendored)}

${VULNERABILITY_DATA}
${missing.length ? `
## Components shipping no licence file of their own

These declare a licence in their manifest but ship no licence file in the
package. The declared licence is the one that applies, with the copyright
holders named below (from the crate's manifest) in the place its text leaves
for them; its standard text is reproduced elsewhere in this file and is the
one published by SPDX at \`https://spdx.org/licenses/\`.

${missing.map((c) => `- ${c.name} ${c.version} — ${c.licence}. Copyright (c) ${holders(c)}.`).join("\n")}
` : ""}
---

# Licence texts

Every licence file found in the components above, reproduced in full. Identical
texts are shown once with the components that share them.

## JavaScript

${texts(npm)}

## Rust

${texts(crates)}

## Vendored data

${texts(vendored)}

## Collector sidecar

${texts(sidecar)}

## Visio converter

${texts(visio)}
`);

console.log(
  `THIRD-PARTY-NOTICES.md: ${npm.length} npm packages, ${crates.length} crates, ` +
  `${grouped(all).length} distinct licence texts` +
  (missing.length ? `, ${missing.length} with no licence file of their own` : "") +
  (fileCopyleft.length ? `, ${fileCopyleft.length} MPL-2.0` : ""),
);
