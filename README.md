# lynx-ota

[![CI](https://github.com/jiunshinn/lynx-ota/actions/workflows/ci.yml/badge.svg)](https://github.com/jiunshinn/lynx-ota/actions/workflows/ci.yml)

Self-hosted over-the-air updates for [Lynx](https://lynxjs.org) apps, written in Rust.

Ship new Lynx bundles (main bundle, lazy bundles, assets) to installed apps without an app store release. Releases are signed, tried on a trial launch first, and rolled back automatically if they crash or fail before their first screen.

```
 lynx-ota CLI ──build, pack, sign──▶ lynx-ota-server ◀──check / download / report── app
 (private key)                       (no private key)                              LynxOtaTemplateProvider
                                                                                   + Rust client core
```

| Crate / dir | What it is |
|---|---|
| `crates/lynx-ota-protocol` | Manifest, Ed25519 signing, version and rollout rules, API types |
| `crates/lynx-ota-server` | axum server with plain-directory storage (`lynx-ota-server` binary) |
| `crates/lynx-ota-cli` | `lynx-ota` binary: `keygen`, `release`, `list`, `rollout`, `disable`, `enable` |
| `crates/lynx-ota-client` | On-device logic: check, download, verify, stage, trial launch, rollback |
| `crates/lynx-ota-ffi` | UniFFI bindings of the client for Swift and Kotlin |
| `native/ios/LynxOtaKit` | `LynxTemplateProvider` and `LynxViewLifecycle` glue (Swift) |
| `native/android` | `AbsTemplateProvider` and `LynxViewClient` glue (Kotlin) |
| `examples/` | iOS and Android apps plus ReactLynx and Vue Lynx test bundles ([guide](examples/README.md)) |

## UI frameworks

lynx-ota ships compiled `.lynx.bundle` files and never looks inside them, so it works with any framework that builds to a Lynx bundle. Tested on device with ReactLynx (`@lynx-js/react`) and [Vue Lynx](https://github.com/Huxpro/vue-lynx), published through the same server to the same unchanged host apps.

## How an update flows

1. `lynx-ota release` runs your Lynx build, packs `dist/` into a deterministic `.tar.gz`, and signs a manifest that holds the archive's SHA-256, the target app, channel, platform, minimum Lynx engine version and native fingerprint.
2. The server checks the signature and archive hash, then stores the release. It can change rollout percentage and the disabled flag, but never the signed content.
3. The app calls `checkForUpdate()` in the background. The server returns the newest release that matches the device's engine version and native fingerprint and includes the device in its rollout bucket.
4. The client verifies the signature with keys compiled into the app, checks the archive hash and size, unpacks it into a temp dir (rejecting `..` paths, symlinks and oversized archives), and moves it into place with one rename. The release is now **pending**.
5. On the next launch, `beginLaunch()` makes it the **trial** and records the launch count on disk *before* Lynx loads anything.
6. Lynx's first-screen callback calls `confirmLaunch()`: the trial becomes **current**, and the old current is kept as **previous**.
7. If Lynx reports a fatal or JS error before first screen, the trial is discarded and the view reloads with the previous bundle. If the app dies before first screen on 2 launches, the 3rd launch discards it. Failed releases are never retried on that device and are reported to the server.
8. The server auto-halts a release when failures reach both thresholds (default 20 reports and 20%). `lynx-ota disable` is the manual kill switch. Devices move to the newest other eligible release, or back to the embedded bundle.

## Quick start

```sh
cargo build --release

# 1. Signing key. Keep keys/prod-1.key out of git; put it in your CI secrets.
./target/release/lynx-ota keygen --key-id prod-1

# 2. Server
export OTA_ADMIN_TOKEN=$(openssl rand -hex 24)
OTA_TRUSTED_KEYS="prod-1=<public key from keygen>" \
OTA_DATA_DIR=./data OTA_BIND=0.0.0.0:8080 \
  ./target/release/lynx-ota-server

# 3. Publish from your Lynx project
export OTA_SERVER=https://ota.example.com
lynx-ota release \
  --app-id my-app --platform ios \
  --build "npm run build" --dist dist --entry main.lynx.bundle \
  --min-engine 3.4 --native-fingerprint ios-1.4.0 \
  --key-file keys/prod-1.key --rollout 10

lynx-ota list --app-id my-app
lynx-ota rollout <release-id> 50
lynx-ota disable <release-id>
```

Put the server behind HTTPS (a reverse proxy or load balancer). Signatures protect the content, but TLS keeps update checks and the admin token private.

### `--min-engine` and `--native-fingerprint`

- `--min-engine` is the lowest Lynx engine version that can run the build. Set it to the engine version your Lynx build targets. A bundle on an older engine fails with error 10204, so the server never offers it to those devices.
- `--native-fingerprint` must equal the fingerprint compiled into the app builds that should get the release. Change it whenever native modules, custom elements or the Lynx SDK change. The app's native version (`ios-1.4.0`) works; a hash of your native dependency lockfile is stricter.

## App integration

### iOS

```sh
./scripts/build-ios.sh   # build/ios/LynxOtaFFI.xcframework + build/ios/bindings/lynx_ota_ffi.swift
```

Add the XCFramework, `lynx_ota_ffi.swift` and `native/ios/LynxOtaKit/*.swift` to your target. Lynx headers must be visible to Swift (the bridging header from the Lynx integration guide).

```swift
// AppDelegate
LynxEnv.sharedInstance()
let ota = LynxOtaRuntime.start(
    serverUrl: "https://ota.example.com",
    appId: "my-app",
    engineVersion: "3.4.0",          // the Lynx pod version you ship
    nativeFingerprint: "ios-1.4.0",
    trustedKeys: ["prod-1": "<public key>"]
)
ota?.checkForUpdateInBackground()

// ViewController
let lynxView = LynxView { builder in
    builder.config = LynxConfig(provider: LynxOtaTemplateProvider(ota: LynxOtaRuntime.shared?.ota))
    builder.screenSize = self.view.frame.size
}
if let ota = LynxOtaRuntime.shared?.ota {
    lifecycle = LynxOtaLifecycle(ota: ota) { $0.loadTemplate(fromURL: "main.lynx", initData: nil) }
    lynxView.addLifecycleClient(lifecycle!)   // keep `lifecycle` as a property
}
lynxView.loadTemplate(fromURL: "main.lynx", initData: nil)
```

### Android

```sh
cargo install cargo-ndk
./scripts/build-android.sh   # build/android/jniLibs + build/android/kotlin
```

Copy `jniLibs` to `app/src/main/jniLibs`, add the generated Kotlin and `native/android/src/main/java` to your sources, and add `implementation("net.java.dev.jna:jna:5.14.0@aar")`.

```kotlin
// Application.onCreate
LynxOtaRuntime.start(
    context = this,
    serverUrl = "https://ota.example.com",
    appId = "my-app",
    engineVersion = "3.4.0",
    nativeFingerprint = "android-1.4.0",
    trustedKeys = mapOf("prod-1" to "<public key>"),
)
LynxOtaRuntime.checkForUpdateInBackground()

// Activity
val builder = LynxViewBuilder()
builder.setTemplateProvider(LynxOtaTemplateProvider(this, LynxOtaRuntime.ota))
val lynxView = builder.build(this)
LynxOtaRuntime.ota?.let { ota ->
    lynxView.addLynxViewClient(LynxOtaViewClient(ota) { lynxView.renderTemplateUrl("main.lynx.bundle", "") })
}
lynxView.renderTemplateUrl("main.lynx.bundle", "")
```

## Server API

| Method | Path | Auth | Purpose |
|---|---|---|---|
| GET | `/v1/update?app_id&channel&platform&engine_version&native_fingerprint&device_id[&current_release]` | none | `{"action":"none"}`, `{"action":"update",...}` or `{"action":"revert_to_embedded"}` |
| GET | `/v1/releases/{id}/archive` | none | archive bytes (immutable, cacheable) |
| POST | `/v1/reports` | none | `success`, `load_error` or `crash` |
| PUT | `/v1/releases/{id}/archive` | admin | upload archive |
| PUT | `/v1/releases/{id}/manifest?rollout=N` | admin | publish signed manifest |
| GET | `/v1/releases` | admin | list |
| PATCH | `/v1/releases/{id}` | admin | `{"rollout_percent":N}` / `{"disabled":bool}` |

Server settings (flag or env): `OTA_BIND`, `OTA_DATA_DIR`, `OTA_ADMIN_TOKEN`, `OTA_TRUSTED_KEYS`, `OTA_HALT_MIN_FAILURES`, `OTA_HALT_FAILURE_PERCENT`, `OTA_MAX_ARCHIVE_MB`.

## Key rotation

Apps accept any key in their `trustedKeys`. To rotate: ship an app build that trusts both the old and new key, add the new key to `OTA_TRUSTED_KEYS`, sign new releases with it, and later remove the old key. Removing a key from the server also withdraws every release signed with it on restart.

## Tests

```sh
cargo test --workspace
```

CI runs rustfmt, clippy and the tests, builds the iOS XCFramework and the Android libraries, compiles both example apps against the real Lynx SDKs, and builds the example bundles.

`crates/lynx-ota-server/tests/e2e.rs` runs the real server and drives the CLI and client libraries through a full lifecycle: publish, download, trial, confirm, engine-version filtering, crash-loop rollback, auto-halt across devices, kill switch, revert to embedded and restore from disk. It also covers staged rollout distribution, admin auth, and rejection of untrusted signatures and mismatched archives.

## Device testing

Tested on an iOS 26.5 Simulator (iPhone 17) and an Android 17 Emulator (Pixel Fold) with Lynx 4.1.0, using the apps in [`examples/`](examples/README.md). You can repeat every scenario below with them.

| Scenario | iOS | Android |
|---|---|---|
| Fresh install runs the embedded bundle | pass | pass |
| Download, trial launch, first screen confirms | pass | pass |
| Release that throws at render rolls back on the same launch | pass | pass |
| Release that hangs before first screen rolls back on the 3rd launch | pass | pass |
| Release needing a newer engine is never offered | pass | pass |
| Kill switch skips releases that failed on the device and falls back to embedded | pass | pass |
| Re-enabled release comes back | pass | pass |
| Vue Lynx bundle | pass | pass |

## Known limits

- **Single server instance.** Storage is a local directory with an in-memory index. For several instances, move releases to S3 and metadata to Postgres behind the same API.
- **Reports are unauthenticated.** Anyone who knows a release ID can send fake failure reports and trigger an auto-halt. That only pauses the release (devices fall back), but raise the thresholds or put the reports endpoint behind app attestation if that matters to you.
- **Full downloads only.** There are no binary diffs yet.
- **No dashboard.** The CLI covers publishing and rollout control.
- **Lynx's own Android libraries are not 16 KB aligned** (Lynx 4.1.0). Android 15+ shows a compatibility dialog until Lynx fixes this. `liblynx_ota_ffi.so` is built 16 KB aligned and `build-android.sh` checks it.
- **App store rules.** Apple and Google allow downloaded interpreted code that doesn't change the app's main purpose. Keep OTA releases within that.

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option. The example host apps are based on [lynx-family/integrating-lynx-demo-projects](https://github.com/lynx-family/integrating-lynx-demo-projects) (Apache-2.0).
