// Lay libvisio's command-line converter for the Windows installer.
//
//     node scripts/windows-libvisio.mjs [--out src-tauri/visio] [--cache <dir>]
//
// A folder of Visio stencils (.vss, .vssx, .vsd) becomes icons through
// libvisio's vss2xhtml and vsd2xhtml. Linux and the Mac install them from
// their package managers; Windows has none that a person would have, so the
// Windows installer carries them. They come from MSYS2's UCRT64 repository:
// each package listed in scripts/visio/packages.json is downloaded, checked
// against the SHA-256 pinned there before anything is read from it, and only
// the files the manifest names are taken out of it, written under the name
// the manifest gives (never a path read from the archive). The result is a
// flat folder of two programs and the DLLs they load, which
// tauri.visio.conf.json ships as a resource beside the application, and
// shapeconv.rs finds next to the executable.
//
// Runs anywhere Node 22.15 or later runs (it decompresses Zstandard
// itself), so the folder can also be laid on Linux to try the programs
// under Wine. The binaries are never committed: src-tauri/visio/ is ignored.
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import zlib from "node:zlib";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "..");

/** The pinned list: what to download, its checksum, what to take from it. */
export function readManifest(path = join(here, "visio", "packages.json")) {
  const manifest = JSON.parse(readFileSync(path, "utf8"));
  for (const p of manifest.packages) {
    if (!/^[0-9a-f]{64}$/.test(p.sha256)) throw new Error(`${p.name}: no SHA-256 pinned`);
    if (!/^[\w.+-]+\.pkg\.tar\.zst$/.test(p.file)) throw new Error(`${p.name}: ${p.file} is not a package file name`);
    for (const t of p.take) {
      // A flat folder: every file taken is written under its own base name,
      // and a name that could leave the folder is refused outright.
      const name = basename(t);
      if (!/^[\w.+-]+\.(exe|dll)$/i.test(name)) throw new Error(`${p.name}: ${t} is not a program or a library`);
    }
  }
  return manifest;
}

/** SHA-256 of a buffer, hex. */
export const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");

/** The archive refused unless it is exactly the pinned one. */
export function verified(pkg, bytes) {
  const got = sha256(bytes);
  if (got !== pkg.sha256) throw new Error(`${pkg.file}: SHA-256 ${got} is not the pinned ${pkg.sha256}`);
  return bytes;
}

/** A Zstandard stream decompressed, by Node itself. */
export function unzstd(bytes) {
  if (typeof zlib.zstdDecompressSync !== "function") {
    throw new Error(`Node ${process.version} cannot decompress Zstandard; Node 22.15 or later is needed`);
  }
  return zlib.zstdDecompressSync(bytes);
}

/**
 * The regular files of a tar archive, as `Map<path, Buffer>`, reading only
 * the entries `wanted` names. ustar, with the pax extended header (`x`) and
 * the GNU long name (`L`) that package archives use for long paths.
 */
export function untar(tar, wanted) {
  const out = new Map();
  const str = (buf) => buf.toString("utf8").replace(/\0.*$/s, "");
  const num = (buf) => parseInt(str(buf).trim() || "0", 8);
  let at = 0;
  let longName = null;
  while (at + 512 <= tar.length) {
    const header = tar.subarray(at, at + 512);
    if (header.every((b) => b === 0)) break;
    const size = num(header.subarray(124, 136));
    const type = String.fromCharCode(header[156] || 48);
    const prefix = str(header.subarray(345, 500));
    let name = str(header.subarray(0, 100));
    if (prefix) name = `${prefix}/${name}`;
    const body = tar.subarray(at + 512, at + 512 + size);
    at += 512 + Math.ceil(size / 512) * 512;
    if (type === "x") {
      const path = body.toString("utf8").split("\n").map((l) => l.match(/^\d+ path=(.*)$/)).find(Boolean);
      if (path) longName = path[1];
      continue;
    }
    if (type === "L") {
      longName = str(body);
      continue;
    }
    if (longName) {
      name = longName;
      longName = null;
    }
    name = name.replace(/^\.\//, "");
    if ((type === "0" || type === "\0") && wanted.has(name)) out.set(name, Buffer.from(body));
  }
  return out;
}

async function download(url) {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
  return Buffer.from(await res.arrayBuffer());
}

/** Lay every package's files under `out`, from `cache` where already fetched. */
export async function lay({ out, cache, manifest = readManifest(), fetchBytes = download, log = console.log }) {
  mkdirSync(cache, { recursive: true });
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  let bytes = 0;
  const laid = [];
  for (const pkg of manifest.packages) {
    const cached = join(cache, pkg.file);
    let archive = existsSync(cached) ? readFileSync(cached) : null;
    if (!archive || sha256(archive) !== pkg.sha256) {
      archive = await fetchBytes(manifest.repository + pkg.file);
      verified(pkg, archive);
      writeFileSync(cached, archive);
    }
    verified(pkg, archive);
    const files = untar(unzstd(archive), new Set(pkg.take));
    for (const t of pkg.take) {
      const body = files.get(t);
      if (!body) throw new Error(`${pkg.file} holds no ${t}`);
      writeFileSync(join(out, basename(t)), body);
      bytes += body.length;
      laid.push(basename(t));
    }
    log(`${pkg.name} ${pkg.version}: ${pkg.take.map((t) => basename(t)).join(", ")}`);
  }
  return { files: laid, bytes };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const arg = (flag, fallback) => {
    const i = process.argv.indexOf(flag);
    return i > 0 ? process.argv[i + 1] : fallback;
  };
  const out = resolve(arg("--out", join(root, "src-tauri", "visio")));
  const temp = process.env.RUNNER_TEMP ?? join(root, "target");
  const cache = resolve(arg("--cache", join(temp, "visio-packages")));
  try {
    const { files, bytes } = await lay({ out, cache });
    console.log(`libvisio's converter laid under ${out}: ${files.length} files, ${(bytes / 1024 / 1024).toFixed(1)} MB`);
  } catch (e) {
    console.error(`windows-libvisio: ${e instanceof Error ? e.message : e}`);
    process.exit(1);
  }
}
