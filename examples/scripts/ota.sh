#!/usr/bin/env bash
# Runs the lynx-ota CLI against the local example server, e.g.
#   scripts/ota.sh list    scripts/ota.sh disable <release-id>
set -euo pipefail
source "$(dirname "$0")/common.sh"
exec "$CLI" "$@"
