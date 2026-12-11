#!/usr/bin/env bash
# Builds LynxOtaFFI.xcframework and the Swift bindings into build/ios.
# Add both, plus native/ios/LynxOtaKit/*.swift, to your Xcode target.
set -euo pipefail
cd "$(dirname "$0")/.."

PROFILE="${PROFILE:-mobile}"
OUT=build/ios
TARGETS=(aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios)

rustup target add "${TARGETS[@]}" >/dev/null
for t in "${TARGETS[@]}"; do
  IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-13.0}" \
    cargo build -p lynx-ota-ffi --lib --profile "$PROFILE" --target "$t"
done

# Bindings are generated from a host build; the API is identical.
cargo build -p lynx-ota-ffi --lib
rm -rf "$OUT" && mkdir -p "$OUT/bindings" "$OUT/headers" "$OUT/sim"
cargo run -q -p lynx-ota-ffi --features bindgen --bin uniffi-bindgen -- \
  generate --library target/debug/liblynx_ota_ffi.dylib --language swift --no-format --out-dir "$OUT/bindings"

cp "$OUT/bindings/lynx_ota_ffiFFI.h" "$OUT/headers/"
cp "$OUT/bindings/lynx_ota_ffiFFI.modulemap" "$OUT/headers/module.modulemap"

lipo -create \
  "target/aarch64-apple-ios-sim/$PROFILE/liblynx_ota_ffi.a" \
  "target/x86_64-apple-ios/$PROFILE/liblynx_ota_ffi.a" \
  -output "$OUT/sim/liblynx_ota_ffi.a"

xcodebuild -create-xcframework \
  -library "target/aarch64-apple-ios/$PROFILE/liblynx_ota_ffi.a" -headers "$OUT/headers" \
  -library "$OUT/sim/liblynx_ota_ffi.a" -headers "$OUT/headers" \
  -output "$OUT/LynxOtaFFI.xcframework" >/dev/null

echo "done:"
echo "  $OUT/LynxOtaFFI.xcframework"
echo "  $OUT/bindings/lynx_ota_ffi.swift"
