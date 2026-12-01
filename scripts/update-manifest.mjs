/**
 * The update file as the application reads it once a release's installers
 * are where its update can fetch them.
 *
 * The release job writes `latest.json` with each installer's address in the
 * source repository's release, which nobody without access can open. The
 * installers are then put, as release assets, in a repository kept for
 * them, and this rewrites each address to that asset: the address the
 * application's pass is good for, and the only one it is shown to.
 *
 *   node scripts/update-manifest.mjs latest.json assets.json owner/name
 *
 * `assets.json` is a list of `{ name, id }`, as the release's assets are
 * listed. The new file goes to standard output; nothing is written.
 */
import { readFileSync, realpathSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

/** The address of one asset of a repository's release. */
export function assetAddress(repo, id) {
  if (!/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(repo)) throw new Error(`not a repository: ${repo}`);
  if (!Number.isInteger(id) || id <= 0) throw new Error(`not an asset: ${id}`);
  return `https://api.github.com/repos/${repo}/releases/assets/${id}`;
}

/** The file an address ends in, as it was named when uploaded. */
function fileOf(address) {
  return decodeURIComponent(new URL(address).pathname.split('/').pop() ?? '');
}

/**
 * `manifest` with every platform's installer at its asset in `repo`.
 * Refuses a platform whose installer is not among the assets, and two
 * assets of one name: an update that points nowhere is worse than none.
 */
export function withInstallers(manifest, assets, repo) {
  if (!manifest || typeof manifest.version !== 'string' || !manifest.platforms) throw new Error('not an update file');
  const platforms = {};
  for (const [platform, entry] of Object.entries(manifest.platforms)) {
    const name = fileOf(entry.url);
    const found = assets.filter((a) => a.name === name);
    if (found.length !== 1) throw new Error(`${platform}: ${found.length} assets named ${name}`);
    if (typeof entry.signature !== 'string' || entry.signature.length === 0) throw new Error(`${platform}: no signature`);
    platforms[platform] = { ...entry, url: assetAddress(repo, found[0].id) };
  }
  return { ...manifest, platforms };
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

if (isProgramRun()) {
  const [manifestPath, assetsPath, repo] = process.argv.slice(2);
  if (!manifestPath || !assetsPath || !repo) {
    console.error('usage: update-manifest.mjs latest.json assets.json owner/name');
    process.exit(1);
  }
  const out = withInstallers(JSON.parse(readFileSync(manifestPath, 'utf8')), JSON.parse(readFileSync(assetsPath, 'utf8')), repo);
  process.stdout.write(`${JSON.stringify(out, null, 2)}\n`);
}
