#!/usr/bin/env node
// The check every document runs before it is copied to the public page, and
// the copy itself. Customer data must never reach a public document, so a
// guide that names an address, a host or a picture that is not a generic
// example fails here, before anything is copied.
//
//   node scripts/public-docs-check.mjs            check the documents
//   node scripts/public-docs-check.mjs --copy DIR check, then copy them to DIR
import { copyFileSync, existsSync, readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');

/** Each document the public page carries, as a path under the repository
 *  and the name it has there. */
export const PUBLIC_DOCS = [
  ['docs/PRIVACY.md', 'PRIVACY.md'],
  ['LICENSE', 'LICENSE'],
  ['THIRD-PARTY-NOTICES.md', 'THIRD-PARTY-NOTICES.md'],
  ['docs/RELEASE-NOTES.md', 'RELEASE-NOTES.md'],
  ['docs/USER_GUIDE.md', 'USER_GUIDE.md'],
  ['docs/INSTALL-WINDOWS.md', 'INSTALL-WINDOWS.md'],
  ['docs/INSTALL-MACOS.md', 'INSTALL-MACOS.md'],
  ['docs/SECURITY-OVERVIEW.md', 'SECURITY-OVERVIEW.md'],
  ['docs/ADMIN-POLICY.md', 'ADMIN-POLICY.md'],
];

/** The documents that are checked for addresses, hosts and pictures: the
 *  guides, which show examples. */
export const CHECKED_DOCS = PUBLIC_DOCS.map(([p]) => p).filter((p) =>
  /USER_GUIDE|INSTALL-|SECURITY-OVERVIEW|ADMIN-POLICY/.test(p),
);

/** Pictures the guides may show: none yet. A name is added here only when
 *  the picture is drawn from generic example data. */
export const ALLOWED_IMAGES = [];

/** Names that are the product's own or generic examples. */
const ALLOWED_HOSTS = [
  /^(?:[a-z0-9-]+\.)*example\.(?:com|net|org)$/,
  /^localhost$/,
  /^updates\.ritajit\.com$/,
  /^(?:www\.)?github\.com$/,
  /^(?:[a-z0-9-]+\.)*githubusercontent\.com$/,
  // The vendors' own addresses the guides name because the app reaches them
  // or the person is sent to them; none is a customer's.
  /^go\.microsoft\.com$/,
  /^draw\.io$/,
  /^reactflow\.dev$/,
  /^api\.(?:anthropic|openai|meraki)\.com$/,
  /^api\.github\.com$/,
  /^api\.(?:us|eu|apj|au|in|uae)\.security\.cisco\.com$/,
  /^(?:id|apix)\.cisco\.com$/,
  /^services\.nvd\.nist\.gov$/,
  /^www\.cisa\.gov$/,
  /^security\.paloaltonetworks\.com$/,
  // Application identifiers and extended-attribute names, not hosts.
  /^com\.(?:ritajit|apple)(?:\.[a-z0-9.-]+)?$/,
  // Windows' own names in the commands a guide gives for a server: its
  // types and one of its optional features, not hosts.
  /^security\.principal\.windows(?:principal|identity|builtinrole)$/,
  /^openssh\.server$/,
  // .NET's hash functions, in the command that reads a certificate's fingerprint.
  /^security\.cryptography$/,
];

const NOT_A_HOST_SUFFIX = new Set([
  'md', 'json', 'yml', 'yaml', 'toml', 'txt', 'log', 'csv', 'pdf', 'docx', 'xlsx', 'pptx',
  'exe', 'msi', 'dmg', 'app', 'pkg', 'zip', 'gz', 'tar', 'sh', 'ps1', 'bat', 'py', 'rs', 'ts',
  'tsx', 'js', 'mjs', 'html', 'css', 'svg', 'png', 'jpg', 'jpeg', 'gif', 'db', 'sqlite', 'lic',
  'key', 'pub', 'sig', 'conf', 'cfg', 'ini', 'xml', 'sock', 'dll', 'plist', 'cer', 'crt', 'pem',
  'vsdx', 'drawio', 'cab', 'bak', 'out', 'ssh', 'raw', 'ics', 'jsonl', 'corelens',
]);

function ipv4Allowed(ip) {
  const o = ip.split('.').map(Number);
  if (o.some((n) => n > 255)) return true; // a version string, not an address
  if (ip === '127.0.0.1') return true;
  if (ip === '0.0.0.0') return true;
  return (
    (o[0] === 192 && o[1] === 0 && o[2] === 2) ||
    (o[0] === 198 && o[1] === 51 && o[2] === 100) ||
    (o[0] === 203 && o[1] === 0 && o[2] === 113)
  );
}

function ipv6Allowed(a) {
  const t = a.toLowerCase();
  return t === '::1' || t === 'fe80::' || t.startsWith('2001:db8:') || t.startsWith('2001:db8::') || t === '2001:db8';
}

/** Returns a list of problems found in one document's text. */
export function checkText(name, text) {
  const problems = [];
  const lines = text.split('\n');
  lines.forEach((line, i) => {
    const at = (what) => problems.push(`${name}:${i + 1}: ${what}`);
    // After a tilde it is the version in a Windows feature's name
    // (OpenSSH.Server~~~~0.0.1.0), not an address.
    for (const m of line.matchAll(/(?<![\w.~])(\d{1,3}(?:\.\d{1,3}){3})(?![\w.]*\d)(?:\/\d{1,2})?/g)) {
      if (!ipv4Allowed(m[1])) at(`address ${m[0]} is not a documentation address`);
    }
    for (const m of line.matchAll(/(?<![\w:])((?:[0-9a-fA-F]{1,4}:){2,7}[0-9a-fA-F]{0,4}|(?:[0-9a-fA-F]{1,4}:)+:[0-9a-fA-F]*|::1)(?![\w:])/g)) {
      // A clock time such as 12:30:45 is not an address.
      if (/^\d{1,2}:\d{2}(:\d{2})?$/.test(m[1])) continue;
      if (!ipv6Allowed(m[1])) at(`address ${m[1]} is not a documentation address`);
    }
    for (const m of line.matchAll(/(?<![\w@./-])((?:[a-zA-Z0-9-]+\.)+[a-zA-Z]{2,24})(?![\w-])/g)) {
      const host = m[1].toLowerCase();
      const suffix = host.slice(host.lastIndexOf('.') + 1);
      if (NOT_A_HOST_SUFFIX.has(suffix)) continue;
      if (/^\d+(\.\d+)+$/.test(host)) continue;
      if (ALLOWED_HOSTS.some((re) => re.test(host))) continue;
      at(`host ${m[1]} is not a generic example`);
    }
    for (const m of line.matchAll(/!\[[^\]]*\]\(([^)\s]+)[^)]*\)|<img[^>]*\ssrc=["']([^"']+)["']/gi)) {
      const src = m[1] ?? m[2];
      if (!ALLOWED_IMAGES.includes(src)) at(`image ${src} is not on the list of generic pictures`);
    }
    for (const m of line.matchAll(/\bgithub\.com\/([\w.-]+)\/([\w.-]+)/g)) {
      if (m[1] !== 'Ritaj-LLC') at(`link to ${m[0]} is not the publisher's`);
    }
    if (/malmoola\/Corelens-Desktop-AI/i.test(line)) at('names the private repository');
    if (/(?<![\w-])(LT|D)-[0-9]{1,4}\b/.test(line)) at('carries an internal id');
  });
  return problems;
}

export function checkAll(base = root) {
  const problems = [];
  for (const [path] of PUBLIC_DOCS) {
    const file = join(base, path);
    if (!existsSync(file)) {
      // The notices are generated and may be absent from a bare checkout.
      if (path === 'THIRD-PARTY-NOTICES.md') continue;
      problems.push(`${path}: missing`);
      continue;
    }
    const text = readFileSync(file, 'utf8');
    if (/malmoola\/Corelens-Desktop-AI/i.test(text)) problems.push(`${path}: names the private repository`);
    if (CHECKED_DOCS.includes(path)) problems.push(...checkText(path, text));
  }
  return problems;
}

function main() {
  const args = process.argv.slice(2);
  const problems = checkAll();
  if (problems.length) {
    console.error(problems.join('\n'));
    console.error(`\n${problems.length} problem(s); nothing copied.`);
    process.exit(1);
  }
  const i = args.indexOf('--copy');
  if (i >= 0) {
    const dest = args[i + 1];
    if (!dest || !existsSync(dest)) {
      console.error('--copy needs an existing folder');
      process.exit(2);
    }
    for (const [path, name] of PUBLIC_DOCS) {
      if (existsSync(join(root, path))) copyFileSync(join(root, path), join(dest, name));
    }
    console.log(`Copied the public documents to ${dest}`);
  } else {
    console.log('The public documents are clean.');
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
