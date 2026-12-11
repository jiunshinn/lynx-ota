import UIKit

@UIApplicationMain
class AppDelegate: UIResponder, UIApplicationDelegate {
  var window: UIWindow?

  func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
    LynxEnv.sharedInstance()
    let ota = LynxOtaRuntime.start(
      serverUrl: ExampleConfig.serverUrl,
      appId: ExampleConfig.appId,
      engineVersion: ExampleConfig.engineVersion,
      nativeFingerprint: ExampleConfig.nativeFingerprint,
      trustedKeys: ExampleConfig.trustedKeys
    )
    let b = ota?.launchBundle
    NSLog("[lynx-ota-test] launch bundle: \(b.map { "\($0.releaseId) trial=\($0.isTrial)" } ?? "embedded")")
    return true
  }
}
