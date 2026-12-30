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
 * `folder` holds `latest.json`, the file every copy asks. That one file
 * is written and no other: whatever else is in the folder is left as it
 * is. An older version than the one that is live is refused unless
 * `--older` is said. Nothing is committed or pushed here; one line is
 * printed when the file was written.
 *
 *   node scripts/update-manifest.mjs --public-repository
 *
 * prints the public repository's name, which is written down here alone.
 */
import { existsSync, mkdirSync, readFileSync, realpathSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

/** The file every copy asks for the newest release. */
export const LATEST = 'latest.json';

/** The public repository whose releases hold the installers: release
 *  `v<version>`, one asset for each file an update installs. */
export const PUBLIC_REPO = 'Ritaj-LLC/corelens-desktop-ai-public';

/** The public address of one file of a release: what anybody's browser
 *  would download it from. */
export function publicAddress(version, name, repo = PUBLIC_REPO) {
  if (!/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(repo) || repo.split('/').some((part) => /^\.+$/.test(part))) throw new Error(`not a repository: ${repo}`);
  if (!parts(version)) throw new Error(`not a release version: ${version}`);
  if (typeof name !== 'string' || !/^[A-Za-z0-9][A-Za-z0-9 _.-]*$/.test(name)) throw new Error(`not a file name: ${name}`);
  return `https://github.com/${repo}/releases/download/v${version}/${encodeURIComponent(name)}`;
}

/** The file an address ends in, as it was named when uploaded. */
function fileOf(address) {
  return decodeURIComponent(new URL(address).pathname.split('/').pop() ?? '');
}

/**
 * `manifest` with every platform's installer at its public address in
 * `repo`'s release of that version. The platforms are the ones the file
 * was given with: a release without a Windows installer stays without one. Refuses a platform whose installer is
 * not among that release's assets, and two assets of one name: an update
 * that points nowhere is worse than none.
 */
export function withInstallers(manifest, assets, repo = PUBLIC_REPO) {
  if (!manifest || typeof manifest.version !== 'string' || !manifest.platforms) throw new Error('not an update file');
  // A release names the platforms it has files for, which need not be all
  // of them; one that names none offers nothing to anybody.
  if (Object.keys(manifest.platforms).length === 0) throw new Error('the update file names no platform');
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
 * `folder`, and says what was written. `latest.json` is the one file
 * written: nothing else in the folder is made, changed or removed.
 *
 * - A newer version than the live one, or the first: it replaces it.
 * - The same version: written only when its content differs (a release
 *   cut again for the same version has new files under new signatures),
 *   so a second run for a release changes nothing.
 * - An older version is refused unless `older`.
 *
 * Returns `{ version, live, latest }`: the version put, the one that was
 * live (null when there was none that can be read), and whether
 * `latest.json` was written.
 */
export function putAtAddress(folder, published, { older = false } = {}) {
  const version = versionOf(published);
  if (!version) throw new Error('the file to publish is not an update file');
  if (parts(version).length > 3) throw new Error(`not a release version: ${version}`);
  const latestPath = join(folder, LATEST);
  const was = existsSync(latestPath) ? readFileSync(latestPath, 'utf8') : null;
  const live = was === null ? null : versionOf(was);
  const order = live === null ? 1 : compareVersions(version, live);
  if (order < 0 && !older) {
    throw new Error(`the update address says ${live}, which is newer than ${version}: nothing is published (say --older to put it back)`);
  }
  mkdirSync(folder, { recursive: true });
  const latest = was !== published;
  if (latest) writeWhole(latestPath, published);
  return { version, live, latest };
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
