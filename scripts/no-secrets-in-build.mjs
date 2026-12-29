/**
 * Fails when something that was built holds a secret.
 *
 *   node scripts/no-secrets-in-build.mjs <file or folder>...
 *
 * Every file given is read as bytes, a folder with everything under it,
 * and searched for what must never be in a build that is handed out:
 *
 *   - a GitHub token;
 *   - a private key in PEM form: its header line with a key's text after it
 *     (the header alone is in any program that can read a key file, and is
 *     not a key);
 *   - a minisign or rsign secret key: the comment line such a key file
 *     begins with, as text or inside base64, which is how the updater's
 *     signing key is handed to a build;
 *   - an AWS access key id, an Anthropic or OpenAI key, a Slack token;
 *   - the value of each environment variable named in NO_SECRETS_VALUES, a
 *     list of variable names with commas between them: the secrets the
 *     build itself was given. A value shorter than eight characters is not
 *     searched for, and that is said.
 *
 * Each is looked for as UTF-8 and as UTF-16LE, which is how a Windows
 * program keeps much of its text.
 *
 * A finding is one line, `::error title=Secrets in the build::`, naming the
 * file, the kind and the byte it starts at, and never what was found. The
 * exit code is 1 when there is any finding, 2 when nothing could be
 * searched, and 0 otherwise.
 */
import { readFileSync, readdirSync, realpathSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

/** The shortest value of a named variable that is searched for: a shorter
 *  one is found by chance in any large file. */
export const SHORTEST_VALUE = 8;

/** A file is searched a piece at a time, each piece beginning this far
 *  before the end of the one before, so nothing is missed at a join. */
const PIECE = 32 * 1024 * 1024;
const OVERLAP = 16 * 1024;

/** The comment line a minisign or rsign key file or signature begins with. */
const COMMENT = 'untrusted comment:';
const BASE64_COMMENT = Buffer.from(COMMENT).toString('base64');
/** Such a line of a secret key. A signature's own comment says which key
 *  made it ("signature from ... secret key") and is not a key. */
const SECRET_KEY_LINE = new RegExp(`${COMMENT} (?!signature from)[^\\r\\n\\0]{0,80}secret key`);

/**
 * What is looked for: `kind` as a finding names it, and `find`, a pattern
 * with the `g` flag. `holds`, where there is one, is asked of each match
 * and decides whether it is a finding.
 */
export const KINDS = [
  { kind: 'GitHub token', find: /(?<![A-Za-z0-9_])github_pat_[A-Za-z0-9_]{40,}/g },
  { kind: 'GitHub token', find: /(?<![A-Za-z0-9_])gh[pousr]_[A-Za-z0-9]{36,}/g },
  {
    kind: 'private key (PEM)',
    // The header, the line end (also as it is written inside JSON), the
    // header lines of an encrypted key, then the key's own text.
    find: /-----BEGIN (?:[A-Z0-9]+ ){0,4}PRIVATE KEY-----(?:\\[rn]|[\r\n\t ]|Proc-Type: [^\r\n\\]{1,40}|DEK-Info: [^\r\n\\]{1,80}){1,12}[A-Za-z0-9+/]{32,}/g,
  },
  { kind: 'minisign secret key', find: new RegExp(SECRET_KEY_LINE.source, 'g') },
  {
    kind: 'minisign secret key (base64)',
    find: new RegExp(`${BASE64_COMMENT}[A-Za-z0-9+/]{16,}={0,2}`, 'g'),
    holds: (text) => SECRET_KEY_LINE.test(Buffer.from(text.slice(0, 400), 'base64').toString('latin1')),
  },
  { kind: 'AWS access key id', find: /(?<![A-Za-z0-9])AKIA[0-9A-Z]{16}(?![A-Za-z0-9])/g },
  { kind: 'Anthropic key', find: /(?<![A-Za-z0-9])sk-ant-[A-Za-z0-9_-]{20,}/g },
  { kind: 'OpenAI key', find: /(?<![A-Za-z0-9])sk-proj-[A-Za-z0-9_-]{20,}/g },
  { kind: 'OpenAI key', find: /(?<![A-Za-z0-9_-])sk-[A-Za-z0-9]{40,}/g },
  { kind: 'Slack token', find: /(?<![A-Za-z0-9])xox[baprs]-[A-Za-z0-9-]{10,}/g },
];

/**
 * The secrets a build was given, from the variables named in `names` (a
 * list with commas between them) as `env` holds them: `{ values, notes }`.
 * A value is `{ name, value }`; a note says why a name is not searched for.
 */
export function namedValues(names, env) {
  const values = [];
  const notes = [];
  for (const name of (names ?? '').split(',').map((n) => n.trim()).filter(Boolean)) {
    const value = (env[name] ?? '').trim();
    if (value.length === 0) notes.push(`${name}: not set, so not searched for`);
    else if (value.length < SHORTEST_VALUE) notes.push(`${name}: shorter than ${SHORTEST_VALUE} characters, so not searched for`);
    else values.push({ name, value });
  }
  return { values, notes };
}

/**
 * Every finding in `bytes`: `{ kind, offset, encoding }`, in the order
 * they are met, each place once. `values` are the build's own secrets, as
 * [`namedValues`] gives them; a finding of one names its variable.
 */
export function findSecrets(bytes, values = []) {
  const found = new Map();
  const add = (kind, offset, encoding) => {
    const key = `${kind}@${offset}`;
    if (!found.has(key)) found.set(key, { kind, offset, encoding });
  };
  for (let from = 0; from < bytes.length; from += PIECE - OVERLAP) {
    const piece = bytes.subarray(from, Math.min(bytes.length, from + PIECE));
    // One byte to a character: what is looked for is ASCII, and the byte a
    // match starts at is its place in the text.
    const views = [{ text: piece.toString('latin1'), at: (i) => from + i, encoding: 'UTF-8' }];
    // Two bytes to a character, from an even byte and from an odd one.
    for (const shift of [0, 1]) {
      const wide = piece.subarray(shift, shift + 2 * Math.floor((piece.length - shift) / 2));
      views.push({ text: wide.toString('utf16le'), at: (i) => from + shift + 2 * i, encoding: 'UTF-16LE' });
    }
    for (const view of views) {
      for (const { kind, find, holds } of KINDS) {
        find.lastIndex = 0;
        for (let m = find.exec(view.text); m !== null; m = find.exec(view.text)) {
          if (!holds || holds(m[0])) add(kind, view.at(m.index), view.encoding);
        }
      }
    }
    if (from + PIECE >= bytes.length) break;
  }
  for (const { name, value } of values) {
    for (const encoding of ['utf8', 'utf16le']) {
      const needle = Buffer.from(value, encoding);
      for (let at = bytes.indexOf(needle); at !== -1; at = bytes.indexOf(needle, at + 1)) {
        add(`the value of ${name}`, at, encoding === 'utf8' ? 'UTF-8' : 'UTF-16LE');
      }
    }
  }
  return [...found.values()].sort((a, b) => a.offset - b.offset);
}

/** Every file at or under each path, in a steady order. A link is not
 *  followed out of what was named. */
export function filesUnder(paths) {
  const files = [];
  const walk = (path) => {
    const is = statSync(path);
    if (is.isDirectory()) {
      for (const entry of readdirSync(path, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))) {
        if (entry.isDirectory()) walk(join(path, entry.name));
        else if (entry.isFile()) files.push(join(path, entry.name));
      }
    } else if (is.isFile()) {
      files.push(path);
    }
  };
  for (const path of paths) walk(path);
  return files;
}

/**
 * Searches everything at `paths` and gives `{ code, lines }`: the exit
 * code and what to print. No line holds anything that was found.
 */
export function check(paths, env = {}) {
  const lines = [];
  if (paths.length === 0) return { code: 2, lines: ['usage: no-secrets-in-build.mjs <file or folder>...'] };
  const { values, notes } = namedValues(env.NO_SECRETS_VALUES, env);
  lines.push(...notes);
  let files;
  try {
    files = filesUnder(paths);
  } catch (e) {
    return { code: 2, lines: [...lines, `::error title=Secrets in the build::${e?.code === 'ENOENT' ? `nothing to search at ${e.path}` : 'what was named could not be read'}`] };
  }
  if (files.length === 0) return { code: 2, lines: [...lines, '::error title=Secrets in the build::no file to search: the build is not where it was looked for'] };
  let findings = 0;
  let size = 0;
  for (const file of files) {
    const bytes = readFileSync(file);
    size += bytes.length;
    for (const { kind, offset, encoding } of findSecrets(bytes, values)) {
      findings += 1;
      lines.push(`::error title=Secrets in the build::${file}: ${kind} at byte ${offset} (${encoding})`);
    }
  }
  const searched = `${files.length} ${files.length === 1 ? 'file' : 'files'}, ${size} bytes`;
  const also = values.length > 0 ? `, and for the value of ${values.map((v) => v.name).join(', ')}` : '';
  lines.push(findings === 0 ? `No secret in the build: ${searched} searched${also}.` : `${findings} found in ${searched}. The build is not to be handed out.`);
  return { code: findings === 0 ? 0 : 1, lines };
}

function isProgramRun() {
  try {
    return Boolean(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url));
  } catch {
    return false;
  }
}

if (isProgramRun()) {
  const { code, lines } = check(process.argv.slice(2), process.env);
  for (const line of lines) console.log(line);
  process.exit(code);
}
