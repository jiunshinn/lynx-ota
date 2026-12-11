#!/usr/bin/env bash
# Runs the update server in the foreground with data in examples/.local.
set -euo pipefail
source "$(dirname "$0")/common.sh"
[ -f "$KEY" ] || { echo "run scripts/setup.sh first" >&2; exit 1; }
OTA_TRUSTED_KEYS="$KEY_ID=$(cat "$LOCAL/keys/$KEY_ID.pub")" \
OTA_DATA_DIR="$LOCAL/server-data" \
OTA_BIND="127.0.0.1:$PORT" \
  exec "$SERVER_BIN"
