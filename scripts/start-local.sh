#!/bin/bash
# Run the agent computer directly on a Linux host (no Docker).
#   sudo ./scripts/start-local.sh        # per-agent Linux users (recommended)
#   ./scripts/start-local.sh             # single user, per-agent home dirs
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN="$ROOT/service/target/release/asyris-agentpc"
[ -x "$BIN" ] || (cd "$ROOT/service" && cargo build --release)
export AGENTPC_TOKEN=${AGENTPC_TOKEN:-$(cat "$ROOT/.token" 2>/dev/null || true)}
if [ -z "$AGENTPC_TOKEN" ]; then
  AGENTPC_TOKEN=$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n'); echo -n "$AGENTPC_TOKEN" > "$ROOT/.token"; chmod 600 "$ROOT/.token"
fi
export AGENTPC_SCRIPTS="$ROOT/scripts" AGENTPC_WEB="$ROOT/web"
export AGENTPC_DATA=${AGENTPC_DATA:-$ROOT/var}
export AGENTPC_BIND=${AGENTPC_BIND:-127.0.0.1:8797}
exec "$BIN"
