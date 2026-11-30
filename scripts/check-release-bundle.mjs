#!/usr/bin/env node
// Checks a built page before it is put in an installer: no source maps, no
// reference to one, no hook the browser harnesses use to reach the store, and
// no path of the machine it was built on. Exits 1 and says what it found.
//
//   node scripts/check-release-bundle.mjs dist
import { readdirSync, readFileSync, statSync } from 'fs';
import { join, relative } from 'path';

const dir = process.argv[2];
if (!dir) {
  console.error('usage: check-release-bundle.mjs <built folder>');
  process.exit(2);
}

function files(d) {
  return readdirSync(d).flatMap((n) => {
    const p = join(d, n);
    return statSync(p).isDirectory() ? files(p) : [p];
  });
}

const all = files(dir);
const found = [];
if (all.length === 0) found.push(`${dir} is empty: nothing was built there`);

const TEXT = /\.(html|js|mjs|cjs|css|json|svg|txt)$/i;
const rules = [
  [/sourceMappingURL=/, 'a reference to a source map'],
  [/__cvStore/, "the harnesses' hook into the store (__cvStore)"],
  [/\/home\/[a-z_][\w.-]*\//, 'a path of the machine it was built on'],
  [/\/Users\/[\w.-]+\//, 'a path of the machine it was built on'],
  [/[A-Z]:(\\\\|\\)(Users|a)(\\\\|\\)/, 'a path of the machine it was built on'],
];

for (const f of all) {
  const name = relative(dir, f);
  if (/\.map$/i.test(f)) {
    found.push(`${name}: a source map`);
    continue;
  }
  if (!TEXT.test(f)) continue;
  const text = readFileSync(f, 'utf8');
  for (const [re, what] of rules) {
    const m = text.match(re);
    if (m) found.push(`${name}: ${what} (${m[0]})`);
  }
}

if (found.length) {
  console.error(`The built page in ${dir} is not fit to ship:`);
  for (const f of found) console.error(`  ${f}`);
  process.exit(1);
}
console.log(`${dir}: ${all.length} files, no source map, no debug hook, no build path`);
