#!/usr/bin/env bash
# Runs every browser harness in e2e/ against a dev server it starts, one
# after another, and prints one line per harness with its time. Exits 1 if
# any failed; the failing harnesses' output is in $OUT_DIR.
#
# Left out: benchmarks and profilers (bench-*, perf, profile-*, domcount),
# screenshot makers (linkshots, storeshots, elkshots) and the helpers the harnesses
# import (fixture, kept-keyboard, harness). Those are run by hand.
set -uo pipefail
cd "$(dirname "$0")/.."
# PORT: the dev server's port. Unset or 0, the system picks a free one, so
# runs side by side on one machine (several CI runners, several worktrees)
# never meet on a port; given, it must be free, and the run stops if not.
PORT=${PORT:-0}
# OUT_DIR: where the logs go. Each run has a directory of its own unless one
# is named.
OUT_DIR=${OUT_DIR:-harness-logs/run-$(date +%Y%m%d-%H%M%S)-$$}
EACH_TIMEOUT=${EACH_TIMEOUT:-900}
# ONLY: a regular expression; only the harnesses whose names match run.
ONLY=${ONLY:-}
mkdir -p "$OUT_DIR"
# Vite's dependency cache, for this run alone: two servers optimising into
# one cache directory at once overwrite each other's files.
cache=$(mktemp -d "${TMPDIR:-/tmp}/corelens-harness-vite.XXXXXX")

# The project's own Vite config, with file watching off: nothing changes
# during a run, and watching the whole tree runs into the system's limit on
# file watchers. The server says which port it is listening on once it is;
# that line, not something answering on the port, is what the run waits for:
# with runs side by side, whatever answers may be another run's server. The
# page's import() calls are counted as work in progress (see
# scripts/harness-imports.mjs), so a harness's settle waits for them.
PORT="$PORT" CACHE="$cache" PLUGIN="$PWD/scripts/harness-imports.mjs" node --input-type=module -e '
  const http = await import("node:http");
  const { pathToFileURL } = await import("node:url");
  const { createServer } = await import("vite");
  const trackImports = (await import(pathToFileURL(process.env.PLUGIN).href)).default;
  // The HTTP server is made here rather than by Vite, which reads a port of
  // 0 as "the default" rather than as "any free one".
  const httpServer = http.createServer();
  const vite = await createServer({
    cacheDir: process.env.CACHE,
    appType: "spa",
    plugins: [trackImports()],
    server: { middlewareMode: true, hmr: { server: httpServer }, watch: { ignored: [() => true] } },
  });
  httpServer.on("request", vite.middlewares);
  await new Promise((resolve, reject) => {
    httpServer.once("error", reject);
    httpServer.listen(Number(process.env.PORT), "127.0.0.1", resolve);
  });
  console.log("dev server on", httpServer.address().port);
' > "$OUT_DIR/dev-server.log" 2>&1 &
server=$!
trap 'kill $server 2>/dev/null; wait $server 2>/dev/null; rm -rf "$cache"' EXIT
port=
for _ in $(seq 1 1200); do
  port=$(sed -n 's/^dev server on \([0-9][0-9]*\)$/\1/p' "$OUT_DIR/dev-server.log")
  [ -n "$port" ] && break
  kill -0 $server 2>/dev/null || break
  sleep 0.1
done
[ -n "$port" ] || { echo "the dev server did not start"; cat "$OUT_DIR/dev-server.log"; exit 1; }
echo "dev server on 127.0.0.1:$port; logs in $OUT_DIR"

failed=()
total=0
for f in e2e/*.mjs; do
  name=$(basename "$f" .mjs)
  case "$name" in bench-*|perf|profile-*|domcount|linkshots|storeshots|elkshots|fixture|kept-keyboard|harness) continue ;; esac
  [ -z "$ONLY" ] || [[ "$name" =~ $ONLY ]] || continue
  start=$(date +%s)
  CV_URL="http://127.0.0.1:$port/" timeout "$EACH_TIMEOUT" node "$f" > "$OUT_DIR/$name.log" 2>&1
  rc=$?
  took=$(( $(date +%s) - start )); total=$(( total + took ))
  if [ $rc -eq 0 ]; then
    echo "ok    ${took}s  $name"
    rm -f "$OUT_DIR/$name.log"
  else
    echo "FAIL  ${took}s  $name (exit $rc): $(tail -1 "$OUT_DIR/$name.log")"
    failed+=("$name")
  fi
done
echo "harnesses: ${#failed[@]} failed, ${total}s in all"
[ ${#failed[@]} -eq 0 ] || { echo "failed: ${failed[*]}"; exit 1; }
