#!/usr/bin/env bash
# Builds the test bundles into examples/.local/bundles/<variant> and copies
# the "embedded" one into both apps.
#   ReactLynx: embedded, v1, v2, throw (errors at render), hang (never
#   reaches first screen).  Vue Lynx: vue.
set -euo pipefail
source "$(dirname "$0")/common.sh"
OUT="$LOCAL/bundles"
mkdir -p "$OUT"

cd "$EXAMPLES/lynx-app-react"
[ -d node_modules ] || npm ci --no-audit --no-fund
build() {
  OTA_LABEL="$2" OTA_COLOR="$3" OTA_MODE="$4" npx rspeedy build >/dev/null 2>&1
  rm -rf "$OUT/$1" && cp -R dist "$OUT/$1"
  echo "built $1"
}
build embedded Embedded '#555555' ok
build v1 'OTA v1' '#1e6fd9' ok
build v2 'OTA v2' '#1f9d55' ok
build throw Broken '#c0392b' throw
build hang Hang '#8e44ad' hang

cd "$EXAMPLES/lynx-app-vue"
[ -d node_modules ] || npm ci --no-audit --no-fund
npx rspeedy build >/dev/null 2>&1
rm -rf "$OUT/vue" && cp -R dist "$OUT/vue"
echo "built vue"

cp "$OUT/embedded/main.lynx.bundle" "$EXAMPLES/ios/main.lynx.bundle"
cp "$OUT/embedded/main.lynx.bundle" "$EXAMPLES/android/app/src/main/assets/main.lynx.bundle"
