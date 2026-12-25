import CoreLocation
import StoreKit
import SwiftRs
import Tauri
import UIKit
import WebKit

class BannerArgs: Decodable {
  let adUnitId: String
  let background: String?
}

class BarsArgs: Decodable {
  let dark: Bool
}

class AwakeArgs: Decodable {
  let on: Bool
}

class ShareArgs: Decodable {
  let paths: [String]
  let uris: [String]?
  let mime: String?
  let title: String?
}

class PermissionsArgs: Decodable {
  let permissions: [String]?
}

class TrackArgs: Decodable {
  let title: String?
  let resume: Bool?
}

class SinceArgs: Decodable {
  let since: Int?
}

struct PermissionState: Encodable {
  let location: String
  let notifications: String
}

struct Fix: Encodable {
  let lat: Double
  let lon: Double
  let accuracy: Double
  let alt: Double?
  let speed: Double?
  let course: Double?
  let time: Double
  let provider: String
  let stale: Bool
  let count: Int
}

struct Heading: Encodable {
  let deg: Double
  let trueNorth: Bool
}

struct Providers: Encodable {
  let gps: Bool
  let network: Bool
  let compass: Bool
  let permission: Bool
}

struct TrackState: Encodable {
  let recording: Bool
  let startedMs: Double
  let count: Int
  let distance: Double
  let title: String
  var points: [[Double?]]? = nil
  var providers: Providers? = nil
}

struct DeviceInfo: Encodable {
  let sdk: Int
  let model: String
}

struct Layout: Encodable {
  let top: Double
  let bottom: Double
  let banner: Double
}

/// Native helpers for the app's web screens: AdMob bottom banner, safe-area layout,
/// keep-awake, the rating prompt and the share sheet.
///
/// Google's ads SDK ships as a binary xcframework, which only the app target can
/// link, so the banner itself lives in the app (`src-tauri/ios-native`, class
/// `AppBannerProvider`) and this plugin calls it through the Objective-C runtime.
class MobileKitPlugin: Plugin {
  weak var webView: WKWebView?
  var bannerHeight: Double = 0
  var bannerShown = false

  @objc public override func load(webview: WKWebView) {
    self.webView = webview
  }

  func layout() -> Layout {
    let insets = webView?.window?.safeAreaInsets ?? .zero
    return Layout(
      top: Double(insets.top),
      bottom: Double(insets.bottom),
      banner: bannerShown ? bannerHeight : 0)
  }

  func sendLayout() {
    try? trigger("layout", data: layout())
  }

  private func bannerProvider() -> AnyObject? {
    return NSClassFromString("AppBannerProvider")
  }

  @objc public func getLayout(_ invoke: Invoke) {
    DispatchQueue.main.async { invoke.resolve(self.layout()) }
  }

  @objc public func showBanner(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(BannerArgs.self)
    DispatchQueue.main.async {
      guard let webView = self.webView, let host = webView.superview else {
        invoke.reject("The app view is not ready yet")
        return
      }
      guard let provider = self.bannerProvider() else {
        invoke.reject("Ads are not set up in this build (run scripts/ios-add-admob.rb)")
        return
      }
      let options = NSMutableDictionary()
      options["adUnitId"] = args.adUnitId
      options["host"] = host
      if let vc = self.manager.viewController { options["root"] = vc }
      if let hex = args.background, let color = UIColor(hex: hex) { options["background"] = color }
      let result = provider.perform(NSSelectorFromString("show:"), with: options)
      let height = (result?.takeUnretainedValue() as? NSNumber)?.doubleValue ?? 0
      self.bannerHeight = height
      self.bannerShown = height > 0
      self.sendLayout()
      invoke.resolve(self.layout())
    }
  }

  @objc public func hideBanner(_ invoke: Invoke) {
    DispatchQueue.main.async {
      _ = self.bannerProvider()?.perform(NSSelectorFromString("hide"))
      self.bannerShown = false
      self.sendLayout()
      invoke.resolve(self.layout())
    }
  }

  /// Status bar text colour follows the view controller; dark screens want light text.
  @objc public func setSystemBars(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(BarsArgs.self)
    DispatchQueue.main.async {
      self.manager.viewController?.overrideUserInterfaceStyle = args.dark ? .dark : .light
      self.manager.viewController?.setNeedsStatusBarAppearanceUpdate()
      invoke.resolve()
    }
  }

  /// The App Store's rating prompt. Apple decides whether it appears (at most three
  /// times a year per person), so this always resolves, shown or not.
  @objc public func requestReview(_ invoke: Invoke) throws {
    DispatchQueue.main.async {
      if let scene = UIApplication.shared.connectedScenes
        .first(where: { $0.activationState == .foregroundActive }) as? UIWindowScene
      {
        if #available(iOS 16.0, *) {
          AppStore.requestReview(in: scene)
        } else {
          SKStoreReviewController.requestReview(in: scene)
        }
      }
      invoke.resolve()
    }
  }

  @objc public func keepAwake(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(AwakeArgs.self)
    DispatchQueue.main.async {
      UIApplication.shared.isIdleTimerDisabled = args.on
      invoke.resolve()
    }
  }

  @objc public func deviceInfo(_ invoke: Invoke) {
    invoke.resolve(DeviceInfo(sdk: 0, model: UIDevice.current.model))
  }

  @objc public func shareFiles(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(ShareArgs.self)
    DispatchQueue.main.async {
      let items: [Any] = args.paths.map { URL(fileURLWithPath: $0) }
      guard !items.isEmpty, let vc = self.manager.viewController else {
        invoke.reject("Nothing to share")
        return
      }
      let sheet = UIActivityViewController(activityItems: items, applicationActivities: nil)
      sheet.popoverPresentationController?.sourceView = vc.view
      sheet.popoverPresentationController?.sourceRect = CGRect(x: vc.view.bounds.midX, y: vc.view.bounds.maxY - 80, width: 1, height: 1)
      vc.present(sheet, animated: true)
      invoke.resolve()
    }
  }

  @objc public func openSettings(_ invoke: Invoke) {
    DispatchQueue.main.async {
      if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
      invoke.resolve()
    }
  }

  // MARK: Permissions, GPS, compass and recording a hike

  lazy var locationManager: CLLocationManager = {
    let m = CLLocationManager()
    m.delegate = self
    m.desiredAccuracy = kCLLocationAccuracyBest
    m.distanceFilter = kCLDistanceFilterNone
    m.headingFilter = 1
    m.activityType = .fitness
    m.pausesLocationUpdatesAutomatically = false
    return m
  }()
  var pendingAuth: [() -> Void] = []
  var watching = false
  var recording = false
  var startedMs: Double = 0
  var title = ""
  var points: [[Double?]] = []
  var distanceM: Double = 0
  var lastFix: CLLocation?

  private func locationState() -> String {
    let status: CLAuthorizationStatus
    if #available(iOS 14.0, *) {
      status = locationManager.authorizationStatus
    } else {
      status = CLLocationManager.authorizationStatus()
    }
    switch status {
    case .authorizedAlways, .authorizedWhenInUse: return "granted"
    case .denied, .restricted: return "denied"
    default: return "prompt"
    }
  }

  @objc public override func checkPermissions(_ invoke: Invoke) {
    DispatchQueue.main.async { invoke.resolve(PermissionState(location: self.locationState(), notifications: "granted")) }
  }

  @objc public override func requestPermissions(_ invoke: Invoke) {
    let wanted = (try? invoke.parseArgs(PermissionsArgs.self))?.permissions ?? ["location"]
    DispatchQueue.main.async {
      if wanted.contains("location") && self.locationState() == "prompt" {
        self.pendingAuth.append { invoke.resolve(PermissionState(location: self.locationState(), notifications: "granted")) }
        self.locationManager.requestWhenInUseAuthorization()
      } else {
        invoke.resolve(PermissionState(location: self.locationState(), notifications: "granted"))
      }
    }
  }

  private func providers() -> Providers {
    return Providers(gps: CLLocationManager.locationServicesEnabled(), network: true, compass: CLLocationManager.headingAvailable(), permission: locationState() == "granted")
  }

  private func updateManager() {
    let m = locationManager
    if watching || recording {
      m.allowsBackgroundLocationUpdates = recording
      if #available(iOS 11.0, *) { m.showsBackgroundLocationIndicator = recording }
      m.startUpdatingLocation()
    } else {
      m.stopUpdatingLocation()
      m.allowsBackgroundLocationUpdates = false
    }
    if watching && CLLocationManager.headingAvailable() { m.startUpdatingHeading() } else { m.stopUpdatingHeading() }
  }

  @objc public func locationStart(_ invoke: Invoke) {
    DispatchQueue.main.async {
      if self.locationState() != "granted" {
        invoke.reject("permission")
        return
      }
      self.watching = true
      self.updateManager()
      if let l = self.locationManager.location { self.send(l, stale: true) }
      invoke.resolve(self.providers())
    }
  }

  @objc public func locationStop(_ invoke: Invoke) {
    DispatchQueue.main.async {
      self.watching = false
      self.updateManager()
      invoke.resolve()
    }
  }

  private func state(_ withPoints: Int? = nil) -> TrackState {
    var s = TrackState(recording: recording, startedMs: startedMs, count: points.count, distance: distanceM, title: title)
    if let from = withPoints { s.points = from < points.count ? Array(points[max(0, from)...]) : [] }
    return s
  }

  @objc public func trackStart(_ invoke: Invoke) {
    let args = try? invoke.parseArgs(TrackArgs.self)
    DispatchQueue.main.async {
      if self.locationState() != "granted" {
        invoke.reject("permission")
        return
      }
      if !(args?.resume ?? false) || !self.recording {
        self.points = []
        self.distanceM = 0
        self.startedMs = Date().timeIntervalSince1970 * 1000
      }
      self.title = args?.title ?? ""
      self.recording = true
      self.updateManager()
      invoke.resolve(self.state())
    }
  }

  @objc public func trackStop(_ invoke: Invoke) {
    DispatchQueue.main.async {
      self.recording = false
      self.updateManager()
      invoke.resolve(self.state(0))
    }
  }

  @objc public func trackPoints(_ invoke: Invoke) {
    let since = (try? invoke.parseArgs(SinceArgs.self))?.since ?? 0
    DispatchQueue.main.async { invoke.resolve(self.state(since)) }
  }

  @objc public func trackStatus(_ invoke: Invoke) {
    DispatchQueue.main.async {
      var s = self.state()
      s.providers = self.providers()
      invoke.resolve(s)
    }
  }

  fileprivate func record(_ l: CLLocation) {
    guard recording, l.horizontalAccuracy >= 0, l.horizontalAccuracy <= 35 else { return }
    let t = l.timestamp.timeIntervalSince1970 * 1000
    if let last = points.last, let la = last[0], let lo = last[1], let lt = last[3] {
      let d = CLLocation(latitude: la, longitude: lo).distance(from: l)
      let dt = max((t - lt) / 1000, 0.5)
      let minMove = max(4, l.horizontalAccuracy * 0.6)
      if !((d >= minMove && d / dt < 14) || t - lt >= 60000) { return }
      if d >= minMove { distanceM += d }
    }
    points.append([l.coordinate.latitude, l.coordinate.longitude, l.verticalAccuracy >= 0 ? l.altitude : nil, t, l.horizontalAccuracy])
  }

  fileprivate func send(_ l: CLLocation, stale: Bool = false) {
    lastFix = l
    let fix = Fix(
      lat: l.coordinate.latitude, lon: l.coordinate.longitude,
      accuracy: l.horizontalAccuracy >= 0 ? l.horizontalAccuracy : 9999,
      alt: l.verticalAccuracy >= 0 ? l.altitude : nil,
      speed: l.speed >= 0 ? l.speed : nil,
      course: l.course >= 0 ? l.course : nil,
      time: l.timestamp.timeIntervalSince1970 * 1000,
      provider: "gps", stale: stale, count: points.count)
    try? trigger("location", data: fix)
  }
}

extension UIColor {
  convenience init?(hex: String) {
    var s = hex.trimmingCharacters(in: .whitespaces)
    if s.hasPrefix("#") { s.removeFirst() }
    guard s.count == 6, let v = UInt32(s, radix: 16) else { return nil }
    self.init(
      red: CGFloat((v >> 16) & 0xFF) / 255,
      green: CGFloat((v >> 8) & 0xFF) / 255,
      blue: CGFloat(v & 0xFF) / 255,
      alpha: 1)
  }
}

extension MobileKitPlugin: CLLocationManagerDelegate {
  func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
    for l in locations { record(l) }
    if let l = locations.last { send(l) }
  }

  func locationManager(_ manager: CLLocationManager, didUpdateHeading newHeading: CLHeading) {
    let trueNorth = newHeading.trueHeading >= 0
    let deg = trueNorth ? newHeading.trueHeading : newHeading.magneticHeading
    try? trigger("heading", data: Heading(deg: deg, trueNorth: trueNorth))
  }

  func locationManager(_ manager: CLLocationManager, didFailWithError error: Error) {
    try? trigger("providers", data: Providers(gps: CLLocationManager.locationServicesEnabled(), network: true, compass: CLLocationManager.headingAvailable(), permission: true))
  }

  func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
    let waiting = pendingAuth
    pendingAuth = []
    waiting.forEach { $0() }
  }

  func locationManager(_ manager: CLLocationManager, didChangeAuthorization status: CLAuthorizationStatus) {
    locationManagerDidChangeAuthorization(manager)
  }
}

@_cdecl("init_plugin_mobilekit")
func initPlugin() -> Plugin {
  return MobileKitPlugin()
}
