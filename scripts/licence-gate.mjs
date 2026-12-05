// The gate the notices generator applies to every shipped component before
// it writes THIRD-PARTY-NOTICES.md. Corelens is sold under its own licence,
// so a component may ship only if at least one licence it offers allows
// that: no strong copyleft as the only choice, no non-commercial terms, and
// a licence that can be found at all.
//
// The licence strings are SPDX expressions where the package manager gives
// one, and free text where it does not (Python packages often write "GNU
// General Public License v3"), so the patterns read both.

/** Strong copyleft: a licence a proprietary build cannot ship under. The
 *  LGPL and the MPL are not here: both allow use from a larger work under
 *  other terms, and the notices say what each asks. */
export const STRONG_COPYLEFT =
  /\b(?:A?GPL(?:v?\d[\w.+-]*)?|GNU (?:Affero )?General Public Licen[cs]e|SSPL[\w.-]*|Server Side Public Licen[cs]e|EUPL[\w.-]*|European Union Public Licen[cs]e|OSL-\d[\w.]*|Open Software Licen[cs]e|CPAL[\w.-]*|CC-BY-SA[\w.-]*|Attribution-ShareAlike)\b/i;

/** Terms that forbid or limit commercial use, in a licence string. */
export const NON_COMMERCIAL =
  /\b(?:CC-BY-NC[\w.-]*|Attribution-NonCommercial|BUSL[\w.-]*|Business Source Licen[cs]e|Commons[- ]Clause|non-?commercial|PolyForm[- ]Noncommercial[\w.-]*|Elastic-2\.0|Elastic Licen[cs]e)\b/i;

/** The same, in a licence text. Narrower than the string check: permissive
 *  texts can say "commercial or non-commercial", so only the names of the
 *  restrictive licences themselves count here. */
export const NON_COMMERCIAL_TEXT =
  /\b(?:Commons Clause|Business Source License|PolyForm Noncommercial|Attribution-NonCommercial|Elastic License 2\.0)\b/i;

/** Weak copyleft: allowed, with the obligations the notices describe. The
 *  LGPL is copyleft per library; the MPL and the EPL per file, so a program
 *  may use their files unmodified under its own terms, provided their source
 *  is made available. */
export const WEAK_COPYLEFT = /\b(?:LGPL[\w.+-]*|GNU (?:Lesser|Library) General Public Licen[cs]e|MPL[\w.-]*|Mozilla Public Licen[cs]e|EPL[\w.-]*|Eclipse Public Licen[cs]e)\b/i;

/** The GCC Runtime Library Exception: GCC's own runtime libraries
 *  (libgcc, libstdc++) under the GPL-3.0 with the exception that lets a
 *  program compiled by GCC be distributed under any terms. Only this one
 *  exception lifts the GPL here, and only from the GPL-3.0 it is written
 *  for. */
const GCC_RUNTIME = /\bGPL-3\.0(?:-or-later|-only|\+)?\s+WITH\s+GCC-exception-3\.1\b/gi;

/** Any version of the Eclipse Public License, and the one version the
 *  notices describe: the EPL-1.0 asks other things of a distributor (its
 *  patent and source terms differ), so it is not taken for the 2.0. */
const ECLIPSE_ANY = /\b(?:EPL\b|Eclipse Public Licen[cs]e)/i;
const ECLIPSE_2 = /\b(?:EPL-2\.0|Eclipse Public Licen[cs]e(?:\s*[-,]?\s*v(?:ersion)?\s*|\s+)2(?:\.0)?)(?![\d.])/i;
const otherEclipse = (option) => ECLIPSE_ANY.test(option) && !ECLIPSE_2.test(option);

const acceptable = (option) =>
  !STRONG_COPYLEFT.test(option.replace(GCC_RUNTIME, "")) && !NON_COMMERCIAL.test(option) && !otherEclipse(option);
const permissive = (option) => acceptable(option) && !WEAK_COPYLEFT.test(option);

/** The choices a licence string offers: SPDX `OR`, and the older `/`. An
 *  `AND` stays inside its option, so every part of it has to be acceptable. */
export function options(licence) {
  return licence
    .split(/\s+OR\s+|\s*\/\s*/i)
    .map((o) => o.replace(/^[\s(]+|[\s)]+$/g, "").trim())
    .filter(Boolean);
}

/**
 * The verdict on one component: `{ ok: true }`, with `taken` when its
 * licence offers a choice that includes a copyleft (strong or weak) or
 * restricted option beside one it may ship under: the permissive option
 * where there is one (MIT where offered), otherwise the weak copyleft one
 * (the EPL-2.0 of a component under `EPL-2.0 OR GPL-3.0-or-later`), which
 * the notices say it is used under; or `{ ok: false, why }`.
 *
 * `licence` is what the component declares (empty when it declares nothing);
 * `texts` are the licence files found with it.
 */
export function verdict(licence, texts = []) {
  const declared = (licence ?? "").trim();
  if (!declared && texts.length === 0) return { ok: false, why: "no licence declared and no licence file found" };
  const restricted = texts.find((t) => NON_COMMERCIAL_TEXT.test(t));
  if (restricted) return { ok: false, why: `a licence text carries restrictive terms (${restricted.match(NON_COMMERCIAL_TEXT)[0]})` };
  if (!declared) return { ok: true };
  const opts = options(declared);
  const good = opts.filter(acceptable);
  if (good.length === 0) {
    const what = NON_COMMERCIAL.test(declared)
      ? "non-commercial or source-available terms"
      : opts.some(otherEclipse)
        ? "an Eclipse Public License other than 2.0, whose terms the notices do not describe"
        : "strong copyleft with no permissive option";
    return { ok: false, why: `${what}: ${declared}` };
  }
  const free = opts.filter(permissive);
  if (opts.length > 1 && free.length > 0 && free.length < opts.length) return { ok: true, taken: free.find((o) => /^MIT$/i.test(o)) ?? free[0] };
  if (opts.length > 1 && free.length === 0 && good.length < opts.length) return { ok: true, taken: good[0] };
  return { ok: true };
}

/**
 * The gate over every shipped component: `{ failures, choices }`. Each
 * component is `{ name, version, licence, texts }`, with `licence` the
 * declared string (empty when none was declared).
 */
export function gate(components) {
  const failures = [];
  const choices = [];
  for (const c of components) {
    const v = verdict(c.licence, c.texts);
    if (!v.ok) failures.push({ name: c.name, version: c.version, why: v.why });
    else if (v.taken) choices.push({ name: c.name, version: c.version, licence: c.licence, taken: v.taken });
  }
  return { failures, choices };
}
