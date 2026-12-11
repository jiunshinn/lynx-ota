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
# 16 KB page alignment: required by Google Play for Android 15+ devices.
# (NDK r28+ does this by default; r27 and older need the flag.)
RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-Wl,-z,max-page-size=16384" \
cargo ndk "${ndk_args[@]}" --platform "${ANDROID_MIN_SDK:-21}" -o "$OUT/jniLibs" \
  build -p lynx-ota-ffi --lib --profile "$PROFILE"

# Fail the build rather than ship a library Android 15+ flags.
READELF=$(find "${ANDROID_NDK_HOME:-$ANDROID_NDK_ROOT}" -name llvm-readelf 2>/dev/null | head -1)
if [ -n "$READELF" ]; then
  for so in "$OUT"/jniLibs/{arm64-v8a,x86_64}/liblynx_ota_ffi.so; do
    "$READELF" -lW "$so" | awk '$1=="LOAD" && $NF!="0x4000" && $NF!="0x10000" {bad=1} END {exit bad}' \
      || { echo "error: $so is not 16 KB aligned" >&2; exit 1; }
  done
fi

cargo build -p lynx-ota-ffi --lib
lib=target/debug/liblynx_ota_ffi.so
[ -f "$lib" ] || lib=target/debug/liblynx_ota_ffi.dylib
cargo run -q -p lynx-ota-ffi --features bindgen --bin uniffi-bindgen -- \
  generate --library "$lib" --language kotlin --no-format --out-dir "$OUT/kotlin"

echo "done:"
echo "  $OUT/jniLibs   -> app/src/main/jniLibs"
echo "  $OUT/kotlin    -> app/src/main/java (plus native/android/src/main/java)"
