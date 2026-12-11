#!/usr/bin/env bash
# usage: publish.sh <variant> <ios|android> [min-engine]
# Publishes examples/.local/bundles/<variant> and prints the release ID.
set -euo pipefail
source "$(dirname "$0")/common.sh"
variant="$1"; platform="$2"; min_engine="${3:-3.0}"
"$CLI" release --app-id hello-lynx --platform "$platform" \
  --dist "$LOCAL/bundles/$variant" --min-engine "$min_engine" \
  --native-fingerprint "$platform-example-1" \
  --key-file "$KEY" --key-id "$KEY_ID" | sed -n 's/^published \([^ ]*\).*/\1/p'
