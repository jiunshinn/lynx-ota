#!/usr/bin/env bash
# Builds liblynx_ota_ffi.so for each ABI and the Kotlin bindings into
# build/android. Needs the Android NDK (ANDROID_NDK_HOME) and cargo-ndk:
#   cargo install cargo-ndk
set -euo pipefail
cd "$(dirname "$0")/.."

PROFILE="${PROFILE:-mobile}"
OUT=build/android
ABIS=(arm64-v8a armeabi-v7a x86_64)
TARGETS=(aarch64-linux-android armv7-linux-androideabi x86_64-linux-android)

rustup target add "${TARGETS[@]}" >/dev/null
rm -rf "$OUT" && mkdir -p "$OUT/jniLibs" "$OUT/kotlin"
ndk_args=()
for abi in "${ABIS[@]}"; do ndk_args+=(-t "$abi"); done
cargo ndk "${ndk_args[@]}" --platform "${ANDROID_MIN_SDK:-21}" -o "$OUT/jniLibs" \
  build -p lynx-ota-ffi --lib --profile "$PROFILE"

cargo build -p lynx-ota-ffi --lib
lib=target/debug/liblynx_ota_ffi.so
[ -f "$lib" ] || lib=target/debug/liblynx_ota_ffi.dylib
cargo run -q -p lynx-ota-ffi --features bindgen --bin uniffi-bindgen -- \
  generate --library "$lib" --language kotlin --no-format --out-dir "$OUT/kotlin"

echo "done:"
echo "  $OUT/jniLibs   -> app/src/main/jniLibs"
echo "  $OUT/kotlin    -> app/src/main/java (plus native/android/src/main/java)"
