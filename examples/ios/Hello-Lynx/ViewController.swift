import UIKit

class ViewController: UIViewController {
  private var lifecycle: LynxOtaLifecycle?
  private let status = UILabel()

  override func viewDidLoad() {
    super.viewDidLoad()
    let runtime = LynxOtaRuntime.shared

    let lynxView = LynxView { builder in
      builder.config = LynxConfig(provider: LynxOtaTemplateProvider(ota: runtime?.ota))
      builder.screenSize = self.view.frame.size
      builder.fontScale = 1.0
    }
    lynxView.preferredLayoutWidth = self.view.frame.size.width
    lynxView.preferredLayoutHeight = self.view.frame.size.height
    lynxView.layoutWidthMode = .exact
    lynxView.layoutHeightMode = .exact
    self.view.addSubview(lynxView)

    if let ota = runtime?.ota {
      let lifecycle = LynxOtaLifecycle(ota: ota) { [weak self] view in
        NSLog("[lynx-ota-test] rollback, reloading")
        view.loadTemplate(fromURL: "main.lynx", initData: nil)
        self?.refreshStatus(extra: "rolled back")
      }
      lynxView.addLifecycleClient(lifecycle)
      self.lifecycle = lifecycle
    }

    status.numberOfLines = 0
    status.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
    status.textColor = .white
    status.backgroundColor = UIColor.black.withAlphaComponent(0.6)
    status.frame = CGRect(x: 0, y: view.bounds.height - 150, width: view.bounds.width, height: 110)
    view.addSubview(status)
    refreshStatus(extra: "checking...")

    lynxView.loadTemplate(fromURL: "main.lynx", initData: nil)

    runtime?.checkForUpdateInBackground { [weak self] result in
      let text: String
      switch result {
      case .success(let r): text = "check: \(r)"
      case .failure(let e): text = "check failed: \(e)"
      }
      NSLog("[lynx-ota-test] \(text)")
      DispatchQueue.main.async { self?.refreshStatus(extra: text) }
    }
  }

  private func refreshStatus(extra: String) {
    let active = LynxOtaRuntime.shared?.ota.activeBundle()
    let bundle = active.map { "\($0.releaseId)\($0.isTrial ? " (trial)" : "")" } ?? "embedded"
    status.text = "  bundle: \(bundle)\n  \(extra)"
  }
}
