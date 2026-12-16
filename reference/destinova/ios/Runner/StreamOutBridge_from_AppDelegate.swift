/// Streaming the screen to Twitch, YouTube or another RTMP server (lib/stream_out.dart). The screen extension does the
/// streaming (StreamOut in Broadcast/SampleHandler.swift); the app tells it where to, in a file in the shared app
/// group, and opens iOS's Start Broadcast sheet. A broadcast started within two minutes of that is a stream, any other
/// is a screen shared in a call. What the stream is doing comes back in a second file, read here for Dart.
enum StreamOutBridge {
  private static let group = "group.com.destinovacall.app"
  private static var channel: FlutterMethodChannel?
  private static var picker: RPSystemBroadcastPickerView?
  private static var authSession: ASWebAuthenticationSession?

  private static func file(_ name: String) -> URL? {
    FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)?.appendingPathComponent(name)
  }

  // The host app owns the folder visible in Files. Only move completed movies.
  private static let imports = DispatchQueue(label: "com.destinovacall.app.importClips", qos: .utility)
  private static func importClips() {
    imports.async {
      let fm = FileManager.default
      guard let folder = file("ComparisonClips"),
            let files = try? fm.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil),
            let documents = fm.urls(for: .documentDirectory, in: .userDomainMask).first else { return }
      for url in files where url.pathExtension == "mov" {
        let destination = documents.appendingPathComponent(url.lastPathComponent)
        try? fm.moveItem(at: url, to: destination)
      }
    }
  }

  static func start(messenger: FlutterBinaryMessenger) {
    importClips()
    ReplayExport.refresh()
    NotificationCenter.default.addObserver(forName: UIApplication.didBecomeActiveNotification,
                                            object: nil, queue: .main) { _ in importClips(); ReplayExport.refresh() }
    let channel = FlutterMethodChannel(name: "destinova/stream", binaryMessenger: messenger)
    channel.setMethodCallHandler { call, result in
      switch call.method {
      case "start":
        // Answers "armed": the stream itself starts when the person taps Start Broadcast.
        guard var map = call.arguments as? [String: Any], let config = file("stream_out.json") else {
          result("error: the shared folder is missing")
          return
        }
        if let scene = file("stream_scene.plist") { try? FileManager.default.removeItem(at: scene) }
        if let link = file("phone_link.json") { try? FileManager.default.removeItem(at: link) }
        map["armedAt"] = Date().timeIntervalSince1970
        map["session"] = UUID().uuidString
        // The layout's picture and the "Powered by Destinova" badge (lib/stream_overlay.dart) go in their own files,
        // for the extension to lay over the screen.
        // Snapshot each distinct file once. Keep large GIFs and clips out of Flutter's start message.
        let media = config.deletingLastPathComponent().appendingPathComponent("stream_alerts", isDirectory: true)
        do {
          let manager = FileManager.default
          if manager.fileExists(atPath: media.path) { try manager.removeItem(at: media) }
          if var alerts = map["alerts"] as? [String: Any], var profiles = alerts["profiles"] as? [String: [String: Any]] {
            let support = try manager.url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: false)
            try manager.createDirectory(at: media, withIntermediateDirectories: true)
            for (key, var profile) in profiles {
              for field in ["image", "audio"] {
                guard let name = profile[field] as? String else { continue }
                let original: URL
                var snapshot = name
                if name == "ping.wav" {
                  let asset = FlutterDartProject.lookupKey(forAsset: "assets/sounds/ping.wav")
                  guard let path = Bundle.main.path(forResource: asset, ofType: nil) else { throw CocoaError(.fileNoSuchFile) }
                  original = URL(fileURLWithPath: path)
                } else {
                  guard name.hasPrefix("stream_alert"), !name.contains("/") else { throw CocoaError(.fileReadInvalidFileName) }
                  original = support.appendingPathComponent(name)
                  if field == "audio" {
                    guard let ext = profile["ext"] as? String, ["mp3", "wav", "m4a"].contains(ext) else {
                      throw CocoaError(.fileReadInvalidFileName)
                    }
                    snapshot += "." + ext
                  }
                }
                let target = media.appendingPathComponent(snapshot)
                if !manager.fileExists(atPath: target.path) {
                  try manager.copyItem(at: original, to: target)
                  if field == "audio" { _ = try AVAudioFile(forReading: target) }
                }
                profile[field] = snapshot
              }
              profiles[key] = profile
            }
            alerts["profiles"] = profiles
            map["alerts"] = alerts
          }
        } catch {
          result("error: Couldn’t prepare alert media. Check the images and sounds in Alerts.")
          return
        }
        for name in ["overlay", "badge", "verticalOverlay", "verticalBadge"] {
          guard let target = file("stream_\(name).png") else { continue }
          try? FileManager.default.removeItem(at: target)
          if let png = map[name] as? FlutterStandardTypedData, (try? png.data.write(to: target, options: .atomic)) != nil {
            map[name] = "stream_\(name).png"
          } else {
            map.removeValue(forKey: name)
            map.removeValue(forKey: "\(name)Rect")
          }
        }
        if let status = file("stream_out_status.json") { try? FileManager.default.removeItem(at: status) }
        do {
          try JSONSerialization.data(withJSONObject: map).write(to: config, options: .atomic)
        } catch {
          result("error: \(error.localizedDescription)")
          return
        }
        ReplayExport.arm(map)
        showPicker(microphone: map["micButton"] as? Bool ?? false)
        result("armed")
      case "linkStart":
        // "Connect to PC" (lib/phone_link.dart): {key, screen, sound}. Answers "armed"; the extension waits for the
        // PC once the person taps Start Broadcast (PhoneLink in Broadcast/SampleHandler.swift).
        guard var map = call.arguments as? [String: Any], let config = file("phone_link.json") else {
          return result("error: the shared folder is missing")
        }
        map["armedAt"] = Date().timeIntervalSince1970
        // Not a stream to Twitch or YouTube asked for earlier.
        if let other = file("stream_out.json") { try? FileManager.default.removeItem(at: other) }
        if let status = file("phone_link_status.json") { try? FileManager.default.removeItem(at: status) }
        do {
          try JSONSerialization.data(withJSONObject: map).write(to: config, options: .atomic)
        } catch {
          return result("error: \(error.localizedDescription)")
        }
        showPicker(microphone: false)
        result("armed")
      case "linkStatus":
        // {state: waiting, connected or off, at, route?, error?}, or nil before it has started.
        if let status = file("phone_link_status.json"), let data = try? Data(contentsOf: status),
           let map = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] {
          result(map)
        } else {
          result(nil)
        }
      case "linkStop":
        if let config = file("phone_link.json") { try? FileManager.default.removeItem(at: config) }
        CFNotificationCenterPostNotification(
          CFNotificationCenterGetDarwinNotifyCenter(), CFNotificationName(rawValue: "iOS_BroadcastRequestStop" as CFString), nil, nil, true)
        result(nil)
      case "scene":
        // Publish camera settings and PNG together so a frame never mixes two scenes.
        guard var map = call.arguments as? [String: Any], let target = file("stream_scene.plist") else {
          return result(FlutterError(code: "scene", message: "Missing scene or shared folder", details: nil))
        }
        if let png = map["overlay"] as? FlutterStandardTypedData { map["overlay"] = png.data }
        do {
          try PropertyListSerialization.data(fromPropertyList: map, format: .binary, options: 0)
            .write(to: target, options: .atomic)
          result(nil)
        } catch {
          result(FlutterError(code: "scene", message: error.localizedDescription, details: nil))
        }
      case "webAuth":
        // Signing in with Twitch (lib/twitch_sign_in.dart): iOS's sign-in sheet, closed when the page goes to an
        // address with [scheme]. Answers that address, or nil when cancelled.
        guard let args = call.arguments as? [String: Any], let text = args["url"] as? String, let url = URL(string: text),
              let scheme = args["scheme"] as? String else { return result(nil) }
        let session = ASWebAuthenticationSession(url: url, callbackURLScheme: scheme) { callback, _ in
          DispatchQueue.main.async {
            authSession = nil
            result(callback?.absoluteString)
          }
        }
        session.presentationContextProvider = AuthWindow.shared
        session.prefersEphemeralWebBrowserSession = false
        authSession = session
        if !session.start() {
          authSession = nil
          result(nil)
        }
      case "snapshotWeb":
        // A web page in the stream's layout (lib/stream_overlay.dart): drawn once, see-through where the page is,
        // as a PNG. The stream itself can't run a browser (iOS gives it about 50 MB), so it shows this picture.
        guard let args = call.arguments as? [String: Any], let text = args["url"] as? String, let url = URL(string: text),
              let width = (args["width"] as? NSNumber)?.intValue, let height = (args["height"] as? NSNumber)?.intValue
        else { return result(nil) }
        WebSnapshot.take(url: url, width: width, height: height) { png in result(png.map { FlutterStandardTypedData(bytes: $0) }) }
      case "replayPhotos":
        PHPhotoLibrary.requestAuthorization(for: .addOnly) { permission in
          DispatchQueue.main.async { result(permission == .authorized) }
        }
      case "saveReplay":
        result(ReplayRequest.save())
      case "replayExport":
        ReplayExport.refresh()
        result(ReplayExport.message())
      case "stats":
        // The last stream's readings (the extension's stream_stats.txt), for the performance report.
        result(file("stream_stats.txt").flatMap { try? String(contentsOf: $0, encoding: .utf8) })
      case "levels":
        // Your voice's and the phone's sound's volume on the stream (read by the extension every two seconds).
        if let map = call.arguments as? [String: Any], let target = file("stream_levels.json"),
           let data = try? JSONSerialization.data(withJSONObject: map) {
          try? data.write(to: target, options: .atomic)
        }
        result(nil)
      case "testAlert":
        if let target = file("stream_alert_test") {
          try? (call.arguments as? String ?? "").write(to: target, atomically: true, encoding: .utf8)
        }
        // A made-up pop-up on the stream (StreamAlerts in the extension listens for this).
        CFNotificationCenterPostNotification(
          CFNotificationCenterGetDarwinNotifyCenter(), CFNotificationName(rawValue: "com.destinovacall.app.streamAlertTest" as CFString), nil, nil, true)
        result(nil)
      case "disarm":
        ReplayExport.disarm()
        if let config = file("stream_out.json") { try? FileManager.default.removeItem(at: config) }
        result(nil)
      case "stop":
        if let config = file("stream_out.json") { try? FileManager.default.removeItem(at: config) }
        // The extension listens for this (LiveKit's name for "stop the broadcast").
        CFNotificationCenterPostNotification(
          CFNotificationCenterGetDarwinNotifyCenter(), CFNotificationName(rawValue: "iOS_BroadcastRequestStop" as CFString), nil, nil, true)
        result(nil)
      case "status":
        let status = ReplayRequest.readStatus()
        ReplayExport.refresh(status: status)
        if let map = status {
          if map["clip"] != nil { importClips() }
          result(map.merging(["exportStatus": ReplayExport.message()]) { _, current in current })
        } else {
          result(nil)
        }
      default:
        result(FlutterMethodNotImplemented)
      }
    }
    self.channel = channel
  }

  /// iOS's Start Broadcast sheet for the screen extension, with its microphone button when [microphone].
  private static func showPicker(microphone: Bool) {
    let view = RPSystemBroadcastPickerView(frame: CGRect(x: 0, y: 0, width: 44, height: 44))
    view.preferredExtension = Bundle.main.object(forInfoDictionaryKey: "RTCScreenSharingExtension") as? String
    view.showsMicrophoneButton = microphone
    picker = view
    guard let button = view.subviews.compactMap({ $0 as? UIButton }).first else { return }
    button.sendActions(for: .touchUpInside)
  }
}

/// The window iOS's sign-in sheet shows over (StreamOutBridge's "webAuth").
final class AuthWindow: NSObject, ASWebAuthenticationPresentationContextProviding {
  static let shared = AuthWindow()

  func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
    let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
    return scenes.flatMap { $0.windows }.first { $0.isKeyWindow } ?? scenes.first?.windows.first ?? ASPresentationAnchor()
  }
}

/// Draws a web page (a stream overlay from OBS-style tools: alerts boxes, banners, goals) into a see-through PNG, with
/// a hidden web view at the stream's size. Waits for the page to load and a moment more for it to draw.
final class WebSnapshot: NSObject, WKNavigationDelegate {
  private static var running: [WebSnapshot] = []
  private let view: WKWebView
  private let done: (Data?) -> Void
  private var finished = false

  static func take(url: URL, width: Int, height: Int, done: @escaping (Data?) -> Void) {
    let snap = WebSnapshot(width: width, height: height, done: done)
    running.append(snap)
    snap.view.load(URLRequest(url: url, timeoutInterval: 15))
    // A page that never finishes loading: take what's there.
    DispatchQueue.main.asyncAfter(deadline: .now() + 12) { snap.capture() }
  }

  private init(width: Int, height: Int, done: @escaping (Data?) -> Void) {
    let config = WKWebViewConfiguration()
    config.mediaTypesRequiringUserActionForPlayback = .all
    config.websiteDataStore = .nonPersistent()
    // The page is laid out at the stream's size in CSS pixels (as OBS does), drawn at 1x.
    view = WKWebView(frame: CGRect(x: 0, y: 0, width: width, height: height), configuration: config)
    view.isOpaque = false
    view.backgroundColor = .clear
    view.scrollView.backgroundColor = .clear
    view.scrollView.isScrollEnabled = false
    view.alpha = 0.01 // in a window, so it draws, but not seen
    view.isUserInteractionEnabled = false
    self.done = done
    super.init()
    view.navigationDelegate = self
    let window = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
      .flatMap { $0.windows }.first { $0.isKeyWindow }
    window?.insertSubview(view, at: 0)
  }

  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    // Overlays often draw with JavaScript after loading.
    DispatchQueue.main.asyncAfter(deadline: .now() + 2.5) { self.capture() }
  }

  func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { finish(nil) }

  func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
    finish(nil)
  }

  private func capture() {
    guard !finished else { return }
    let config = WKSnapshotConfiguration()
    config.rect = view.bounds
    config.snapshotWidth = NSNumber(value: Double(view.bounds.width))
    config.afterScreenUpdates = true
    view.takeSnapshot(with: config) { [weak self] image, _ in
      guard let image = image else { self?.finish(nil); return }
      let format = UIGraphicsImageRendererFormat()
      format.scale = 1
      format.opaque = false
      let png = UIGraphicsImageRenderer(size: self?.view.bounds.size ?? image.size, format: format).pngData { _ in
        image.draw(in: CGRect(origin: .zero, size: self?.view.bounds.size ?? image.size))
      }
      self?.finish(png)
    }
  }

  private func finish(_ png: Data?) {
    guard !finished else { return }
    finished = true
    view.stopLoading()
    view.removeFromSuperview()
    done(png)
    WebSnapshot.running.removeAll { $0 === self }
  }
}
