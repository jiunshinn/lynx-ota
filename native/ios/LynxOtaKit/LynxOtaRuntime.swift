import Foundation

/// Owns the process-wide OTA client. Start it once in
/// `application(_:didFinishLaunchingWithOptions:)`, before any LynxView loads.
///
/// Requires the generated `lynx_ota_ffi.swift` and `LynxOtaFFI.xcframework`
/// from `scripts/build-ios.sh`.
public final class LynxOtaRuntime {
    public private(set) static var shared: LynxOtaRuntime?

    public let ota: LynxOta
    /// The release chosen for this launch, or `nil` for the embedded bundle.
    public let launchBundle: OtaBundle?

    private init(ota: LynxOta) {
        self.ota = ota
        self.launchBundle = ota.beginLaunch()
    }

    /// Returns `nil` if the config is invalid. The app then runs its
    /// embedded bundle, which is always a safe fallback.
    @discardableResult
    public static func start(
        serverUrl: String,
        appId: String,
        channel: String = "production",
        engineVersion: String,
        nativeFingerprint: String,
        trustedKeys: [String: String]
    ) -> LynxOtaRuntime? {
        if let shared { return shared }
        let config = OtaConfig(
            serverUrl: serverUrl,
            appId: appId,
            channel: channel,
            platform: "ios",
            engineVersion: engineVersion,
            nativeFingerprint: nativeFingerprint,
            deviceId: deviceId(),
            dataDir: dataDir().path,
            trustedKeys: trustedKeys
        )
        do {
            let runtime = LynxOtaRuntime(ota: try LynxOta(config: config))
            shared = runtime
            return runtime
        } catch {
            NSLog("[lynx-ota] disabled: \(error)")
            return nil
        }
    }

    /// Checks for and downloads an update off the main thread. A new release
    /// takes effect on the next launch.
    public func checkForUpdateInBackground(completion: ((Result<OtaCheckResult, Error>) -> Void)? = nil) {
        DispatchQueue.global(qos: .utility).async { [ota] in
            do {
                completion?(.success(try ota.checkForUpdate()))
            } catch {
                NSLog("[lynx-ota] update check failed: \(error)")
                completion?(.failure(error))
            }
        }
    }

    /// Random per-install ID for rollout bucketing. Not linked to the user
    /// or the hardware.
    private static func deviceId() -> String {
        let key = "lynx-ota.device-id"
        if let id = UserDefaults.standard.string(forKey: key) { return id }
        let id = UUID().uuidString
        UserDefaults.standard.set(id, forKey: key)
        return id
    }

    private static func dataDir() -> URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        var dir = base.appendingPathComponent("lynx-ota", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        // Downloaded bundles can be fetched again; keep them out of backups.
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? dir.setResourceValues(values)
        return dir
    }
}
