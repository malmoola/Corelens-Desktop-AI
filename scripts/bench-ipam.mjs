// How long the address register's model takes to build, at the sizes a
// crawled estate reaches. Reported, never asserted: a number on one machine
// is for comparing two builds on that machine.
//
// The register is invented (src/lib/ipamScale.fixture.ts): addresses in
// 198.18.0.0/15, the benchmarking range, and made-up names.
//
//     node scripts/bench-ipam.mjs                 # the default sizes
//     SIZES=2000x20000,5000x50000 RUNS=7 node scripts/bench-ipam.mjs
//
// SIZES is a list of <subnets>x<addresses>. Each size is built RUNS times
// (default 5) after one warm-up; the median and the slowest are printed.
import { build } from "esbuild";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const root = resolve(new URL("..", import.meta.url).pathname);
const sizes = (process.env.SIZES ?? "200x2000,2000x20000,5000x50000")
  .split(",")
  .map((s) => s.trim().split("x").map(Number))
  .filter(([s, a]) => s > 0 && a > 0);
const runs = Math.max(Number(process.env.RUNS ?? 5) || 5, 1);

const dir = mkdtempSync(join(tmpdir(), "bench-ipam-"));
try {
  const out = join(dir, "bench.mjs");
  await build({
    stdin: {
      contents: `export { buildIpam } from './src/lib/ipam';\nexport { scaleRegister } from './src/lib/ipamScale.fixture';`,
      resolveDir: root,
      loader: "ts",
    },
    bundle: true,
    format: "esm",
    platform: "node",
    outfile: out,
    logLevel: "error",
  });
  writeFileSync(join(dir, "package.json"), "{}");
  const { buildIpam, scaleRegister } = await import(pathToFileURL(out).href);

  for (const [subnets, addresses] of sizes) {
    const { nodes, ipam } = scaleRegister({ subnets, addresses });
    buildIpam(nodes, ipam);
    const times = [];
    let model;
    for (let i = 0; i < runs; i++) {
      const t0 = performance.now();
      model = buildIpam(nodes, ipam);
      times.push(performance.now() - t0);
    }
    times.sort((a, b) => a - b);
    const median = times[Math.floor(times.length / 2)];
    console.log(
      `${String(subnets).padStart(6)} subnets ${String(addresses).padStart(7)} addresses: ` +
        `median ${median.toFixed(1)} ms, slowest ${times[times.length - 1].toFixed(1)} ms ` +
        `(${model.blocks.length} blocks, ${model.blocks.reduce((n, b) => n + b.addresses.length, 0)} placed)`,
    );
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
