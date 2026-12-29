/**
 * The update file as the application reads it once a release's installers
 * are where its update can fetch them.
 *
 * The release job writes `latest.json` with each installer's address in the
 * source repository's release. The installers are then put, as release
 * assets, in the public repository kept for them, and this rewrites each
 * address to the file there: a public address anybody can fetch, with no
 * credential. What makes a download safe to install is its signature, which
 * the update file carries and this never touches.
 *
 *   node scripts/update-manifest.mjs latest.json assets.json [owner/name]
 *
 * `assets.json` is a list of `{ name }`, as the public release's assets are
 * listed. The new file goes to standard output; nothing is written.
 *
 * The second use puts that file at the update address, in a checkout of the
 * repository that serves it:
 *
 *   node scripts/update-manifest.mjs --put folder published.json [--older]
 *
 * `folder` holds `latest.json`, the file every copy asks. When the file put
 * there names a newer version than the one that was live, the live file is
 * first kept as `before/<the newer version>.json`: the file a copy of that
 * version asks when its person wants the version before back. Each release
 * has its own, written once and never written over, so what one version
 * goes back to does not change when a later release is published or an
 * earlier one is put back. Nothing is committed or pushed here; one line
 * is printed for each file written.
 *
 * A live file written by an earlier release may still name its installers
 * as assets of the repository they used to be kept in, which is not open to
 * the public. Kept as `before/<version>.json` it is written with each of
 * those addresses as the same file's public address, signatures untouched.
 * The files have to be at that address by then:
 *
 *   node scripts/update-manifest.mjs --to-keep folder published.json
 *
 * prints, before anything is written, one line `version<TAB>file name` for
 * each such file, and nothing when no file would be kept or none is named
 * that way. A file already kept under `before/` is never rewritten.
 *
 *   node scripts/update-manifest.mjs --public-repository
 *
 * prints the public repository's name, which is written down here alone.
 */
import { existsSync, mkdirSync, readFileSync, realpathSync, renameSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

/** The file every copy asks for the newest release. */
export const LATEST = 'latest.json';
/** The folder of the files a copy going back asks: one for each release,
 *  holding the update file that was live before it. */
export const BEFORE = 'before';

/** The public repository whose releases hold the installers: release
 *  `v<version>`, one asset for each file an update installs. */
export const PUBLIC_REPO = 'Ritaj-LLC/corelens-desktop-ai-public';
/** Where the installers were kept before, which is not open to the public.
 *  Named only to recognise an address written by an earlier release. */
export const FORMER_REPO = 'Ritaj-LLC/corelens-desktop-ai-installers';

/** The public address of one file of a release: what anybody's browser
 *  would download it from. */
export function publicAddress(version, name, repo = PUBLIC_REPO) {
  if (!/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(repo) || repo.split('/').some((part) => /^\.+$/.test(part))) throw new Error(`not a repository: ${repo}`);
  if (!parts(version)) throw new Error(`not a release version: ${version}`);
  if (typeof name !== 'string' || !/^[A-Za-z0-9][A-Za-z0-9 _.-]*$/.test(name)) throw new Error(`not a file name: ${name}`);
  return `https://github.com/${repo}/releases/download/v${version}/${encodeURIComponent(name)}`;
}

/** The file a platform's update installs, as a release names it. */
export function installerFile(platform, version) {
  if (!parts(version)) throw new Error(`not a release version: ${version}`);
  if (platform === 'windows-x86_64') return `Corelens-Desktop-AI_${version}_x64-setup.exe`;
  if (platform === 'darwin-aarch64' || platform === 'darwin-x86_64') return 'Corelens-Desktop-AI.app.tar.gz';
  throw new Error(`no installer is known for ${platform}`);
}

/** Whether an address is an asset of the repository the installers used
 *  to be kept in. */
function isFormerAddress(address) {
  const prefix = `https://api.github.com/repos/${FORMER_REPO}/releases/assets/`;
  return typeof address === 'string' && address.startsWith(prefix) && /^\d+$/.test(address.slice(prefix.length));
}

/**
 * The files of an update file (its text) that are named as assets of the
 * former repository: `{ version, files }`, each file's name once. Null
 * when the text is not an update file or names none that way.
 */
export function formerFiles(text) {
  const version = versionOf(text);
  if (!version) return null;
  const platforms = JSON.parse(text).platforms;
  if (!platforms || typeof platforms !== 'object') return null;
  const files = [];
  for (const [platform, entry] of Object.entries(platforms)) {
    if (!isFormerAddress(entry?.url)) continue;
    const name = installerFile(platform, version);
    if (!files.includes(name)) files.push(name);
  }
  return files.length > 0 ? { version, files } : null;
}

/**
 * An update file's text with every installer that is named as an asset of
 * the former repository named at its public address instead. Everything
 * else is as it was: the signatures, the notes, an address that is
 * already somewhere else. A text that names none that way is given back
 * byte for byte.
 */
export function madePublic(text, repo = PUBLIC_REPO) {
  if (!formerFiles(text)) return text;
  const file = JSON.parse(text);
  const platforms = {};
  for (const [platform, entry] of Object.entries(file.platforms)) {
    platforms[platform] = isFormerAddress(entry?.url) ? { ...entry, url: publicAddress(file.version, installerFile(platform, file.version), repo) } : entry;
  }
  return `${JSON.stringify({ ...file, platforms }, null, 2)}\n`;
}

/** The file an address ends in, as it was named when uploaded. */
function fileOf(address) {
  return decodeURIComponent(new URL(address).pathname.split('/').pop() ?? '');
}

/**
 * `manifest` with every platform's installer at its public address in
 * `repo`'s release of that version. Refuses a platform whose installer is
 * not among that release's assets, and two assets of one name: an update
 * that points nowhere is worse than none.
 */
export function withInstallers(manifest, assets, repo = PUBLIC_REPO) {
  if (!manifest || typeof manifest.version !== 'string' || !manifest.platforms) throw new Error('not an update file');
  const platforms = {};
  for (const [platform, entry] of Object.entries(manifest.platforms)) {
    const name = fileOf(entry.url);
    const found = assets.filter((a) => a.name === name);
    if (found.length !== 1) throw new Error(`${platform}: ${found.length} assets named ${name}`);
    if (typeof entry.signature !== 'string' || entry.signature.length === 0) throw new Error(`${platform}: no signature`);
    platforms[platform] = { ...entry, url: publicAddress(manifest.version, name, repo) };
  }
  return { ...manifest, platforms };
}

/** A release version's numbers, `2.31.0` as `[2, 31, 0]`; null when the
 *  text is not one. */
function parts(version) {
  if (typeof version !== 'string' || !/^\d+(\.\d+)*$/.test(version)) return null;
  return version.split('.').map(Number);
}

/** Negative when release `a` is older than `b`, zero when they are the
 *  same, positive when newer. A missing part counts as zero. */
export function compareVersions(a, b) {
  const [x, y] = [parts(a), parts(b)];
  if (!x || !y) throw new Error(`not a release version: ${!x ? a : b}`);
  for (let i = 0; i < Math.max(x.length, y.length); i += 1) {
    const d = (x[i] ?? 0) - (y[i] ?? 0);
    if (d !== 0) return d;
  }
  return 0;
}

/**
 * Where the file that was live before release `version` is kept, from the
 * address's folder: `before/9.2.0.json`. The name is the one a copy of
 * that version asks, which is always three numbers.
 */
export function beforeFile(version) {
  const numbers = parts(version);
  if (!numbers || numbers.length > 3) throw new Error(`not a release version: ${version}`);
  while (numbers.length < 3) numbers.push(0);
  return `${BEFORE}/${numbers.join('.')}.json`;
}

/** The version an update file's text names, or null when it is not one. */
function versionOf(text) {
  try {
    const version = JSON.parse(text).version;
    return parts(version) ? version : null;
  } catch {
    return null;
  }
}

/** Writes a file whole: beside itself first, then into place. */
function writeWhole(path, text) {
  writeFileSync(`${path}.tmp`, text);
  renameSync(`${path}.tmp`, path);
}

/**
 * Puts the update file `published` (its text) at the address kept in
 * `folder`, and says what was written.
 *
 * - A newer version than the live one: the live file is first kept as
 *   that version's `before/<version>.json`, then replaced. A file already
 *   kept for that version is never written over: what the version's copies
 *   were told to go back to stays what it was.
 *   Where the live file names an installer as an asset of the former
 *   repository, the kept file names it at its public address
 *   (`madePublic`); a file kept before is left as it was written.
 * - The same version: nothing is kept, so a second run for a release
 *   changes nothing, and a release cut again for the same version still
 *   has the version before it to go back to.
 * - An older version is refused unless `older`, and with it nothing is
 *   kept: the file of each release that was published is as it was.
 *
 * Returns `{ version, live, latest, before, left }`: the version put, the
 * one that was live (null when there was none), whether `latest.json` was
 * written, the name of the file the live one was kept as (null when none
 * was written), and, when a file was already kept for this version with
 * other content, the version that file names.
 */
export function putAtAddress(folder, published, { older = false } = {}) {
  const version = versionOf(published);
  if (!version) throw new Error('the file to publish is not an update file');
  const beforeName = beforeFile(version);
  const latestPath = join(folder, LATEST);
  const beforePath = join(folder, beforeName);
  const was = existsSync(latestPath) ? readFileSync(latestPath, 'utf8') : null;
  const live = was === null ? null : versionOf(was);
  const order = live === null ? 1 : compareVersions(version, live);
  if (order < 0 && !older) {
    throw new Error(`the update address says ${live}, which is newer than ${version}: nothing is published (say --older to put it back)`);
  }
  mkdirSync(folder, { recursive: true });
  let before = null;
  let left = null;
  if (order > 0 && was !== null && live !== null) {
    if (!existsSync(beforePath)) {
      mkdirSync(dirname(beforePath), { recursive: true });
      // With its installers at their public address where it named them
      // in the repository that is not open to the public.
      writeWhole(beforePath, madePublic(was));
      before = beforeName;
    } else {
      const kept = readFileSync(beforePath, 'utf8');
      if (kept !== was && kept !== madePublic(was)) left = versionOf(kept) ?? 'nothing that can be read';
    }
  }
  const latest = was !== published;
  if (latest) writeWhole(latestPath, published);
  return { version, live, latest, before, left };
}

/**
 * What putting `published` at the address in `folder` would keep that
 * still names files in the former repository: `{ version, files }` of the
 * live file, or null when no file would be kept or it names none that
 * way. Those files have to be at their public address before the file is
 * put there. Writes nothing.
 */
export function toKeep(folder, published) {
  const version = versionOf(published);
  if (!version) throw new Error('the file to publish is not an update file');
  const latestPath = join(folder, LATEST);
  if (!existsSync(latestPath) || existsSync(join(folder, beforeFile(version)))) return null;
  const was = readFileSync(latestPath, 'utf8');
  const live = versionOf(was);
  if (live === null || compareVersions(version, live) <= 0) return null;
  return formerFiles(was);
}

/** Whether this file is the program that was run, also where the folder
 *  it is in was reached through a link: printing nothing there would hand
 *  an empty update file to whoever asked for one. */
function isProgramRun() {
  try {
    return Boolean(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url));
  } catch {
    return false;
  }
}

/** `--put folder published.json [--older]`: the file at the address. */
function put(args) {
  const [folder, publishedPath, flag] = args;
  if (!folder || !publishedPath || (flag !== undefined && flag !== '--older')) {
    console.error('usage: update-manifest.mjs --put folder published.json [--older]');
    process.exit(1);
  }
  try {
    const done = putAtAddress(folder, readFileSync(publishedPath, 'utf8'), { older: flag === '--older' });
    if (done.before) console.log(`${done.before}: ${done.live}, the version before ${done.version}`);
    if (done.left) console.log(`${beforeFile(done.version)}: left as it is (it says ${done.left}, and ${done.live} was live)`);
    if (done.latest) console.log(`${LATEST}: now ${done.version}`);
  } catch (e) {
    console.error(e instanceof Error ? e.message : String(e));
    process.exit(1);
  }
}

if (isProgramRun()) {
  const args = process.argv.slice(2);
  if (args[0] === '--put') {
    put(args.slice(1));
  } else if (args[0] === '--public-repository' && args.length === 1) {
    console.log(PUBLIC_REPO);
  } else if (args[0] === '--to-keep') {
    const [folder, publishedPath] = args.slice(1);
    if (!folder || !publishedPath || args.length !== 3) {
      console.error('usage: update-manifest.mjs --to-keep folder published.json');
      process.exit(1);
    }
    try {
      const kept = toKeep(folder, readFileSync(publishedPath, 'utf8'));
      for (const name of kept?.files ?? []) console.log(`${kept.version}\t${name}`);
    } catch (e) {
      console.error(e instanceof Error ? e.message : String(e));
      process.exit(1);
    }
  } else {
    const [manifestPath, assetsPath, repo] = args;
    if (!manifestPath || !assetsPath || args.length > 3) {
      console.error('usage: update-manifest.mjs latest.json assets.json [owner/name]');
      process.exit(1);
    }
    try {
      const out = withInstallers(JSON.parse(readFileSync(manifestPath, 'utf8')), JSON.parse(readFileSync(assetsPath, 'utf8')), repo ?? PUBLIC_REPO);
      process.stdout.write(`${JSON.stringify(out, null, 2)}\n`);
    } catch (e) {
      console.error(e instanceof Error ? e.message : String(e));
      process.exit(1);
    }
  }
}
