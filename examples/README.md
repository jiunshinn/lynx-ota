# lynx-ota examples

iOS and Android host apps wired to lynx-ota, plus Lynx apps that build the test bundles. These are the apps used for the device tests in the main README.

| Directory | What it is |
|---|---|
| `ios/` | Swift app (Lynx 4.1.0, CocoaPods) using `native/ios/LynxOtaKit` |
| `android/` | Kotlin app (Lynx 4.1.0, Gradle) using `native/android` |
| `lynx-app-react/` | ReactLynx app. One source, 5 variants: `embedded`, `v1`, `v2`, `throw` (errors at render), `hang` (never reaches first screen) |
| `lynx-app-vue/` | Vue Lynx app, to show lynx-ota doesn't depend on the UI framework |
| `scripts/` | Setup, bundle builds, local server and publishing |

The host apps start from [lynx-family/integrating-lynx-demo-projects](https://github.com/lynx-family/integrating-lynx-demo-projects) (Apache-2.0, see `LICENSE-integrating-lynx-demo-projects`). Both apps show a status bar with the running release and the last update check.

## Requirements

Rust, Node 20.19+, Xcode and CocoaPods for iOS, and Android Studio's SDK plus an NDK and `cargo install cargo-ndk` for Android.

## Run it

From the repo root:

```sh
./scripts/build-ios.sh                 # and/or ./scripts/build-android.sh
./examples/scripts/setup.sh            # builds the CLI and server, makes a demo key, writes app config
./examples/scripts/build-bundles.sh    # builds the test bundles into examples/.local/bundles
./examples/scripts/server.sh           # keep this running in its own terminal
```

`setup.sh` writes `OtaConfig.generated.*` files into both apps with the demo public key and the server URL: `127.0.0.1` for the iOS Simulator and `10.0.2.2` for the Android Emulator. For a physical device, rerun it with `OTA_DEVICE_SERVER=http://<your-mac-ip>:18080` and start the server bound to that address.

Build and run the apps:

```sh
cd examples/ios && pod install && open Hello-Lynx.xcworkspace     # run on a simulator
cd examples/android && ./gradlew :app:installDebug                # with an emulator running
```

Each app checks for updates in the background on every launch. A downloaded release starts on the **next** launch.

## Scenarios

Publish with `examples/scripts/publish.sh <variant> <ios|android> [min-engine]`, then relaunch the app.

| Try | Publish | What you should see |
|---|---|---|
| Update | `publish.sh v1 ios` | Launch 1 downloads it, launch 2 shows "OTA v1" |
| Error at render | `publish.sh throw ios` | The release is discarded and v1 reloads on the same launch |
| Freeze at startup | `publish.sh hang ios` | Launches 1 and 2 freeze (kill the app), launch 3 is back on v1 |
| Engine too old | `publish.sh v2 ios 99.0` | Never offered |
| Kill switch | `scripts/ota.sh disable <id>` | The app moves to the newest other release that worked on it, or to the embedded bundle |
| Other framework | `publish.sh vue ios` | The Vue app replaces the React one, with no host app change |

`examples/scripts/ota.sh list` shows releases with their success and failure counts. Everything local (keys, bundles, server data) lives in `examples/.local/`, which is gitignored. Delete it to start over.
