import AVFoundation
import Photos
import UIKit
import ActivityKit

// Assemble movies in the app rather than spending the broadcast extension's
// memory budget on export. Completed jobs are durable until a copy is saved.
enum ReplayExport {
  private static let queue = DispatchQueue(label: "com.destinovacall.replay.export", qos: .utility)
  private static let fm = FileManager.default
  private static var exporting = false
  private static var retry: [URL: Date] = [:]
  private static var status = ""
  private static let lock = NSLock()

  static func message() -> String {
    lock.lock()
    defer { lock.unlock() }
    return status
  }

  private static func note(_ text: String) {
    lock.lock()
    status = text
    lock.unlock()
  }

  private static var pending: [String: Any]?
  private static var expires = Date.distantPast

  static func arm(_ config: [String: Any]) {
    note("")
    pending = ["seconds": config["replaySeconds"] as? Int ?? 0, "session": config["session"] as? String ?? ""]
    expires = Date().addingTimeInterval(120)
    refresh()
  }

  static func disarm() {
    pending = nil
    refresh()
  }

  static func refresh(status: @autoclosure () -> [String: Any]? = ReplayRequest.readStatus()) {
    if #available(iOS 17.0, *) { updateActivity(ReplayRequest.current(in: status())) }
    queue.async { scan() }
  }

  @available(iOS 17.0, *)
  private static func updateActivity(_ active: [String: Any]?) {
    if active != nil || Date() > expires { pending = nil }
    let info = active ?? pending
    let seconds = info?["seconds"] as? Int ?? 0
    let session = info?["session"] as? String
    let activities = Activity<ReplayActivityAttributes>.activities
    for old in activities where old.attributes.session != session || seconds == 0 {
      Task { await old.end(nil, dismissalPolicy: .immediate) }
    }
    guard let session, seconds > 0, UIApplication.shared.applicationState == .active,
          !activities.contains(where: { $0.attributes.session == session }),
          ActivityAuthorizationInfo().areActivitiesEnabled else { return }
    _ = try? Activity.request(attributes: ReplayActivityAttributes(session: session),
                              content: ActivityContent(state: .init(seconds: seconds), staleDate: nil))
  }

  private static func scan() {
    guard !exporting, let container = ReplayRequest.container else { return }
    let root = container.appendingPathComponent("ReplayJobs")
    guard let dirs = try? fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil) else { return }
    for dir in dirs.sorted(by: { $0.lastPathComponent < $1.lastPathComponent }) {
      guard Date() >= (retry[dir] ?? .distantPast), fm.fileExists(atPath: dir.appendingPathComponent("ready").path) else { continue }
      exporting = true
      note("Saving video…")
      do { try assemble(dir) }
      catch { failure(dir) }
      return
    }
  }

  private static func failure(_ dir: URL) {
    exporting = false
    retry[dir] = Date().addingTimeInterval(30)
    note("Couldn’t export video. The segments are kept. Check storage and reopen Destinova.")
  }

  private static func assemble(_ dir: URL) throws {
    // Segment names are zero-padded. Sort them before constructing asset URLs.
    let parts = try fm.contentsOfDirectory(atPath: dir.path)
      .filter { $0.hasSuffix(".mov") && $0 != "assembled.mov" }.sorted()
    let movie = AVMutableComposition()
    guard !parts.isEmpty,
          let video = movie.addMutableTrack(withMediaType: .video, preferredTrackID: kCMPersistentTrackID_Invalid),
          let audio = movie.addMutableTrack(withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid)
    else { throw CocoaError(.fileReadCorruptFile) }
    var cursor = CMTime.zero
    var hasAudio = false
    for part in parts {
      try autoreleasepool {
        let asset = AVURLAsset(url: dir.appendingPathComponent(part))
        guard let track = asset.tracks(withMediaType: .video).first else { throw CocoaError(.fileReadCorruptFile) }
        let range = track.timeRange
        guard range.duration.seconds > 0 else { throw CocoaError(.fileReadCorruptFile) }
        try video.insertTimeRange(range, of: track, at: cursor)
        if let source = asset.tracks(withMediaType: .audio).first {
          let span = range.intersection(source.timeRange)
          if span.duration.seconds > 0 {
            try audio.insertTimeRange(span, of: source, at: CMTimeAdd(cursor, CMTimeSubtract(span.start, range.start)))
            hasAudio = true
          }
        }
        cursor = CMTimeAdd(cursor, range.duration)
      }
    }
    if !hasAudio { movie.removeTrack(audio) }
    guard let export = AVAssetExportSession(asset: movie, presetName: AVAssetExportPresetPassthrough) else {
      throw CocoaError(.fileWriteUnknown)
    }
    let result = dir.appendingPathComponent("assembled.mov")
    try? fm.removeItem(at: result)
    export.outputURL = result
    export.outputFileType = .mov
    export.exportAsynchronously {
      queue.async {
        guard export.status == .completed else { try? fm.removeItem(at: result); failure(dir); return }
        store(result, job: dir)
      }
    }
  }

  private static func store(_ result: URL, job: URL) {
    guard let documents = fm.urls(for: .documentDirectory, in: .userDomainMask).first else { failure(job); return }
    let output = documents.appendingPathComponent(job.lastPathComponent + ".mov")
    do { try fm.moveItem(at: result, to: output) } catch { failure(job); return }
    let photos = fm.fileExists(atPath: job.appendingPathComponent("photos").path)
    retry.removeValue(forKey: job)
    try? fm.removeItem(at: job)
    guard photos && PHPhotoLibrary.authorizationStatus(for: .addOnly) == .authorized else {
      finish(photos ? "Photos unavailable · saved in Files" : "Video saved in Files → Destinova")
      return
    }
    PHPhotoLibrary.shared().performChanges({
      PHAssetChangeRequest.creationRequestForAssetFromVideo(atFileURL: output)
    }) { success, _ in
      queue.async {
        if success { try? fm.removeItem(at: output) }
        finish(success ? "Video saved in Photos" : "Photos unavailable · saved in Files")
      }
    }
  }

  private static func finish(_ message: String) {
    note(message)
    exporting = false
    scan()
  }
}
