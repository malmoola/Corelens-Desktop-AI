#!/usr/bin/env bash
# Runs every browser harness in e2e/ against a dev server it starts, one
# after another, and prints one line per harness with its time. Exits 1 if
# any failed; the failing harnesses' output is in $OUT_DIR.
#
# Left out: benchmarks and profilers (bench-*, perf, profile-*, domcount),
# screenshot makers (linkshots, storeshots, elkshots) and the helpers the harnesses
# import (fixture, kept-keyboard). Those are run by hand.
set -uo pipefail
cd "$(dirname "$0")/.."
PORT=${PORT:-5173}
OUT_DIR=${OUT_DIR:-harness-logs}
EACH_TIMEOUT=${EACH_TIMEOUT:-900}
# ONLY: a regular expression; only the harnesses whose names match run.
ONLY=${ONLY:-}
mkdir -p "$OUT_DIR"

# The project's own Vite config, with file watching off: nothing changes
# during a run, and watching the whole tree runs into the system's limit on
# file watchers.
PORT="$PORT" node --input-type=module -e '
  const { createServer } = await import("vite");
  const server = await createServer({ server: { port: Number(process.env.PORT), strictPort: true, host: "127.0.0.1", watch: { ignored: [() => true] } } });
  await server.listen();
  console.log("dev server on", process.env.PORT);
' > "$OUT_DIR/dev-server.log" 2>&1 &
server=$!
trap 'kill $server 2>/dev/null' EXIT
for _ in $(seq 1 120); do
  curl -sf "http://127.0.0.1:$PORT/" >/dev/null && break
  sleep 1
done
curl -sf "http://127.0.0.1:$PORT/" >/dev/null || { echo "the dev server did not start"; cat "$OUT_DIR/dev-server.log"; exit 1; }

failed=()
total=0
for f in e2e/*.mjs; do
  name=$(basename "$f" .mjs)
  case "$name" in bench-*|perf|profile-*|domcount|linkshots|storeshots|elkshots|fixture|kept-keyboard) continue ;; esac
  [ -z "$ONLY" ] || [[ "$name" =~ $ONLY ]] || continue
  start=$(date +%s)
  CV_URL="http://localhost:$PORT/" timeout "$EACH_TIMEOUT" node "$f" > "$OUT_DIR/$name.log" 2>&1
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
