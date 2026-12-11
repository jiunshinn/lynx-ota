import Foundation

/// `LynxTemplateProvider` that serves files from the active OTA release and
/// falls back to the copy embedded in the app.
///
///     builder.config = LynxConfig(provider: LynxOtaTemplateProvider(ota: LynxOtaRuntime.shared?.ota))
///
/// Lazy bundles and other files requested through the provider resolve
/// inside the same release, so a new main bundle never loads old sub-bundles.
public final class LynxOtaTemplateProvider: NSObject, LynxTemplateProvider {
    private let ota: LynxOta?
    private let embedded: (String) -> Data?

    /// - Parameter embedded: loads the bundled fallback for a URL. The
    ///   default follows the Lynx sample: `main.lynx` -> `main.lynx.bundle`
    ///   in the app bundle.
    public init(ota: LynxOta?, embedded: @escaping (String) -> Data? = LynxOtaTemplateProvider.loadFromMainBundle) {
        self.ota = ota
        self.embedded = embedded
    }

    public static func loadFromMainBundle(_ url: String) -> Data? {
        let path = Bundle.main.path(forResource: url, ofType: "bundle") ?? Bundle.main.path(forResource: url, ofType: nil)
        return path.flatMap { FileManager.default.contents(atPath: $0) }
    }

    public func loadTemplate(withUrl url: String!, onComplete callback: LynxTemplateLoadBlock!) {
        let url = url ?? ""
        if let path = ota?.resolve(url: url), let data = FileManager.default.contents(atPath: path) {
            callback(data, nil)
        } else if let data = embedded(url) {
            callback(data, nil)
        } else {
            callback(nil, NSError(domain: "lynx-ota", code: 404, userInfo: [NSLocalizedDescriptionKey: "No bundle for \(url)"]))
        }
    }
}
