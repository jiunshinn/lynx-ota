import Foundation

/// Confirms a release on first screen and rolls back a trial release that
/// fails before it.
///
///     let lifecycle = LynxOtaLifecycle(ota: runtime.ota) { view in
///         view.loadTemplate(fromURL: "main.lynx", initData: nil)
///     }
///     lynxView.addLifecycleClient(lifecycle)
///
/// Keep a strong reference to it; check whether your Lynx version's
/// `addLifecycleClient` retains clients.
public final class LynxOtaLifecycle: NSObject, LynxViewLifecycle {
    private let ota: LynxOta
    private let reload: (LynxView) -> Void
    private let shouldRollback: (Error) -> Bool

    /// - Parameters:
    ///   - reload: called on the main thread after a rollback. Load the same
    ///     URL again; the provider now serves the fallback.
    ///   - shouldRollback: which errors before first screen discard a trial
    ///     release. Default: fatal errors and JS errors.
    public init(
        ota: LynxOta,
        reload: @escaping (LynxView) -> Void,
        shouldRollback: @escaping (Error) -> Bool = LynxOtaLifecycle.defaultShouldRollback
    ) {
        self.ota = ota
        self.reload = reload
        self.shouldRollback = shouldRollback
    }

    public static func defaultShouldRollback(_ error: Error) -> Bool {
        guard let e = error as? LynxError else { return true }
        return e.isFatal || e.isJSError()
    }

    // Explicit selectors make sure Lynx finds these optional protocol
    // methods regardless of how the header's nullability imports.
    @objc(lynxViewDidFirstScreen:)
    public func lynxViewDidFirstScreen(_ view: LynxView?) {
        do { try ota.confirmLaunch() } catch { NSLog("[lynx-ota] confirm failed: \(error)") }
    }

    // `didRecieveError` is Lynx's spelling.
    @objc(lynxView:didRecieveError:)
    public func lynxView(_ view: LynxView?, didRecieveError error: Error?) {
        guard let error, shouldRollback(error) else { return }
        guard let action = try? ota.reportLaunchFailure(message: "\(error)") else { return }
        if case .reload = action, let view {
            DispatchQueue.main.async { [reload] in reload(view) }
        }
    }
}
