#if canImport(HaishinKit)
import AVFoundation
import HaishinKit

// Files are independent movies starting at sync samples. Keep one partial
// segment at the leading edge, so a replay never begins on a predicted frame.
struct ReplayWindow {
    struct Part {
        let file: URL
        let start: Double
        let end: Double
    }
    let duration: Double
    private(set) var parts: [Part] = []

    mutating func add(_ part: Part) -> [URL] {
        parts.append(part)
        var expired: [URL] = []
        while let first = parts.first, first.end <= part.end - duration {
            expired.append(parts.removeFirst().file)
        }
        return expired
    }

    var seconds: Int {
        guard let first = parts.first, let last = parts.last else { return 0 }
        return Int(min(duration, max(0, last.end - first.start)))
    }
}

// Audio can lead video. Keep the same 64-sample limit, but release drained
// buffers immediately without moving the remaining references on every read.
struct ReplayAudioQueue<Element> {
    private var slots = [Element?](repeating: nil, count: 64)
    private var head = 0
    private var count = 0
    var first: Element? { slots[head] }

    mutating func append(_ sample: Element) {
        if count == slots.count { removeFirst() }
        slots[(head + count) % slots.count] = sample
        count += 1
    }

    mutating func removeFirst() {
        precondition(count > 0)
        slots[head] = nil
        head = (head + 1) % slots.count
        count -= 1
    }
}

// One closed movie can be finishing while the next movie receives samples.
// Save, eviction and cleanup run in order, so a save cannot lose a part to
// eviction. Only a second rollover or shutdown needs to wait for this work.
final class ReplayArchive {
    private let queue = DispatchQueue(label: "com.destinovacall.replay.archive", qos: .userInitiated, autoreleaseFrequency: .workItem)
    private let pending = DispatchGroup()
    private let fm = FileManager.default
    private let root: URL
    private let recording: URL?
    private let photos: Bool
    private let prefix: String
    private var window: ReplayWindow
    private var failure: String?
    private(set) var reserved = 0

    init(root: URL, recording: URL?, duration: Int, photos: Bool, secondary: Bool) {
        self.root = root
        self.recording = recording
        self.photos = photos
        prefix = secondary ? "Replay-Vertical-" : "Replay-"
        window = ReplayWindow(duration: Double(duration))
    }

    // Only the writer queue submits and drains work. The group also protects
    // the writer's reads of reserved and failure between submissions.
    func drain() -> String? {
        pending.wait()
        return failure
    }

    func submit(_ part: ReplayWindow.Part, save: Bool, finalized: @escaping () -> Bool,
                report: @escaping (Int, String?, String?) -> Void) {
        pending.enter()
        queue.async {
            defer { self.pending.leave() }
            if !finalized() {
                self.failure = "Couldn’t finalize recording"
            } else {
                do {
                    if let recording = self.recording {
                        try self.fm.linkItem(at: part.file, to: recording.appendingPathComponent(part.file.lastPathComponent))
                        self.reserved += (try part.file.resourceValues(forKeys: [.fileSizeKey])).fileSize ?? 0
                    }
                    for file in self.window.add(part) { try self.fm.removeItem(at: file) }
                } catch { self.failure = "Couldn’t store recording" }
            }
            report(self.window.seconds, save ? self.snapshot() : nil, self.failure)
        }
    }

    // Called on the archive queue or after draining it on shutdown.
    func snapshot() -> String {
        guard !window.parts.isEmpty else { return "No video buffered yet" }
        let dir = root.appendingPathComponent(prefix + UUID().uuidString)
        do {
            try fm.createDirectory(at: dir, withIntermediateDirectories: false)
            if photos { try Data().write(to: dir.appendingPathComponent("photos")) }
            for part in window.parts {
                try fm.linkItem(at: part.file, to: dir.appendingPathComponent(part.file.lastPathComponent))
            }
            try Data().write(to: dir.appendingPathComponent("ready"), options: .atomic)
            return "Replay captured · open Destinova to finish saving"
        } catch {
            try? fm.removeItem(at: dir)
            return "Replay save failed. Check free space."
        }
    }
}

// Save requests and completed jobs survive the host app being suspended.
// One serial writer, bounded input, no uncompressed video in the buffer.
final class ReplayBuffer {
    let portrait: ReplayBuffer?
    private let secondary: Bool
    let seconds: Int
    let full: Bool
    let photos: Bool
    let id: String
    private let root: URL
    private let ring: URL
    private let recording: URL
    private let request: URL
    private let queue = DispatchQueue(label: "com.destinovacall.replay.writer", qos: .userInitiated)
    private let slots = DispatchSemaphore(value: 48)
    private let fm = FileManager.default
    private let archive: ReplayArchive
    private var writer: AVAssetWriter?
    private var video: AVAssetWriterInput?
    private var audio: AVAssetWriterInput?
    private var samples = ReplayAudioQueue<CMSampleBuffer>()
    private var start = CMTime.invalid
    private var latest = CMTime.invalid
    private var frameDuration = CMTime(value: 1, timescale: 60)
    private var serial = 0
    private var saving = false
    private var stopped = false
    private var timer: DispatchSourceTimer?
    private let lock = NSLock()
    private var note = "Preparing video"
    private var available = 0
    private var forceKeyframe = false
    private var overloaded = false
    private var failed = false

    init?(container: URL, config: [String: Any], secondary: Bool = false) {
        self.secondary = secondary
        let session = UUID(uuidString: config["session"] as? String ?? "") ?? UUID()
        id = session.uuidString
        let duration = (config["replaySeconds"] as? NSNumber)?.intValue ?? 0
        seconds = [15, 30, 60, 120, 180, 300, 600].contains(duration) ? duration : 0
        let record = !secondary && config["fullRecording"] as? Bool == true
        full = record
        guard seconds > 0 || record else { return nil }
        portrait = !secondary && seconds > 0 && config["dualReplay"] as? Bool == true
            ? ReplayBuffer(container: container, config: config, secondary: true) : nil
        photos = config["savePhotos"] as? Bool == true
        root = container.appendingPathComponent("ReplayJobs", isDirectory: true)
        ring = container.appendingPathComponent(secondary ? "ReplayCacheVertical" : "ReplayCache", isDirectory: true)
        recording = root.appendingPathComponent("Recording-" + session.uuidString)
        request = container.appendingPathComponent("save-" + session.uuidString)
        archive = ReplayArchive(root: root, recording: full ? recording : nil, duration: seconds,
                                photos: photos, secondary: secondary)
    }

    func status() -> [String: Any] {
        lock.lock()
        defer { lock.unlock() }
        let second = portrait?.status()
        let message = second.map { "Wide: " + note + " · Vertical: " + ($0["message"] as? String ?? "") }
        return ["session": id, "seconds": seconds, "buffered": available,
                "full": full, "photos": photos, "message": message ?? note, "failed": failed]
    }

    private func update(_ text: String? = nil, failure: Bool = false) {
        lock.lock()
        if let text { note = text }
        failed = failed || failure
        lock.unlock()
    }

    func encoderFailed() {
        queue.async {
            if !self.stopped { self.fail("Encoder unavailable. Wide capture continues.") }
        }
    }

    func begin() {
        portrait?.begin()
        queue.async {
            do {
                try? self.fm.removeItem(at: self.ring)
                try self.fm.createDirectory(at: self.ring, withIntermediateDirectories: true)
                try self.fm.createDirectory(at: self.root, withIntermediateDirectories: true)
                // Only one ReplayKit broadcast runs at a time. Recover completed
                // segments if iOS killed a previous process before it could stop.
                let jobs = self.secondary ? [] : try self.fm.contentsOfDirectory(at: self.root, includingPropertiesForKeys: nil)
                for dir in jobs where dir.lastPathComponent.hasPrefix("Recording-") {
                    let marker = dir.appendingPathComponent("ready")
                    guard !self.fm.fileExists(atPath: marker.path),
                          let files = try? self.fm.contentsOfDirectory(atPath: dir.path) else { continue }
                    if files.contains(where: { $0.hasSuffix(".mov") }) {
                        try? Data().write(to: marker, options: .atomic)
                    } else { try? self.fm.removeItem(at: dir) }
                }
                if self.full {
                    try self.fm.createDirectory(at: self.recording, withIntermediateDirectories: true)
                    try self.destination(self.recording)
                }
                var values = URLResourceValues()
                values.isExcludedFromBackup = true
                for var dir in [self.root, self.ring] { try? dir.setResourceValues(values) }
            } catch { self.fail("Storage unavailable"); return }
            // Only the primary writer consumes save requests.
            guard !self.secondary, self.seconds > 0 else { return }
            let timer = DispatchSource.makeTimerSource(queue: self.queue)
            // Catch requests written before registration or missed notifications.
            timer.schedule(deadline: .now(), repeating: .seconds(1), leeway: .milliseconds(50))
            timer.setEventHandler { [weak self] in self?.poll() }
            self.timer = timer
            timer.resume()
        }
    }

    func checkRequest() {
        queue.async { self.poll() }
    }

    private func poll() {
        guard !stopped else { return }
        guard !secondary, seconds > 0, fm.fileExists(atPath: request.path) else { return }
        try? fm.removeItem(at: request)
        // Consume a Control Center, Live Activity or in-app request once for both writers.
        if let portrait { portrait.queue.async { portrait.requestSave() } }
        requestSave()
        BroadcastMeter.shared.recoverAfterUpload()
    }

    func takeKeyframeRequest() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        let requested = forceKeyframe
        forceKeyframe = false
        return requested
    }

    private func requestSave() {
        guard !stopped else { return }
        saving = true
        if secondary {
            lock.lock()
            forceKeyframe = true
            lock.unlock()
        }
        update("Saving replay…")
    }

    func append(_ sample: CMSampleBuffer, video isVideo: Bool, key: Bool = false) {
        if !isVideo { portrait?.append(sample, video: false) }
        guard slots.wait(timeout: .now()) == .success else {
            // One failure per backlog. No need for a second periodic watchdog.
            lock.lock()
            let notify = !overloaded
            overloaded = true
            lock.unlock()
            if notify {
                queue.async {
                    if !self.stopped { self.fail("Storage couldn’t keep up. Recording stopped.") }
                }
            }
            return
        }
        queue.async {
            defer { self.slots.signal() }
            guard !self.stopped else { return }
            autoreleasepool {
                if isVideo { self.writeVideo(sample, key) }
                else { self.samples.append(sample) }
            }
        }
    }

    private func writeVideo(_ sample: CMSampleBuffer, _ key: Bool) {
        let pts = CMSampleBufferGetPresentationTimeStamp(sample)
        guard pts.seconds.isFinite else { return }
        if key, writer != nil, saving || pts.seconds - start.seconds >= 1.5 {
            guard finishPart(end: pts) else { return }
        }
        if writer == nil {
            guard key, let format = CMSampleBufferGetFormatDescription(sample) else { return }
            do {
                let free = try ring.resourceValues(forKeys: [.volumeAvailableCapacityKey]).volumeAvailableCapacity
                // Leave room to assemble a full movie without removing an earlier save.
                if let free, free < 200_000_000 + reserved {
                    fail("Low storage. Recording stopped."); return
                }
                serial += 1
                let url = ring.appendingPathComponent(String(format: "%09d.mov", serial))
                let out = try AVAssetWriter(outputURL: url, fileType: .mov)
                let v = AVAssetWriterInput(mediaType: .video, outputSettings: nil, sourceFormatHint: format)
                let a = AVAssetWriterInput(mediaType: .audio, outputSettings: [
                    AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: 48000,
                    AVNumberOfChannelsKey: 2, AVEncoderBitRateKey: 128000
                ])
                v.expectsMediaDataInRealTime = true
                a.expectsMediaDataInRealTime = true
                guard out.canAdd(v) else { fail("Video format unavailable"); return }
                out.add(v)
                guard out.canAdd(a) else { fail("Audio format unavailable"); return }
                out.add(a)
                guard out.startWriting() else { fail("Couldn’t open recording"); return }
                out.startSession(atSourceTime: pts)
                writer = out
                video = v
                audio = a
                start = pts
                latest = pts
                if serial == 1 { update(full ? "Recording" : "Buffering") }
            } catch { fail("Couldn’t open recording"); return }
        }
        guard let video, video.isReadyForMoreMediaData, video.append(sample) else {
            fail("Video writer stalled"); return
        }
        if full { segmentBytes += CMSampleBufferGetTotalSampleSize(sample) }
        if pts > latest { latest = pts }
        let duration = CMSampleBufferGetDuration(sample)
        if duration.seconds.isFinite && duration.seconds > 0 { frameDuration = duration }
        // Keep the last few mixed audio buffers until the next keyframe is known.
        drainAudio(until: latest.seconds - 0.12)
    }

    private func drainAudio(until time: Double) {
        guard let audio else { return }
        while let sample = samples.first {
            let at = CMSampleBufferGetPresentationTimeStamp(sample).seconds
            if at >= time { break }
            if at >= start.seconds {
                guard audio.isReadyForMoreMediaData else { break }
                if !audio.append(sample) { fail("Couldn’t record audio"); return }
            }
            samples.removeFirst()
        }
    }

    // Include the in-flight movie in the next storage check. Allow a little
    // extra for the audio track and container until we know the exact size.
    private var segmentBytes = 0
    private var reserved = 0
    private func finishPart(end: CMTime) -> Bool {
        guard let out = writer, end > start else { return false }
        if let message = archive.drain() { fail(message); return false }
        if full {
            reserved = archive.reserved + segmentBytes + 1_000_000
            segmentBytes = 0
        }
        drainAudio(until: end.seconds)
        guard !stopped else { return false }
        out.endSession(atSourceTime: end)
        video?.markAsFinished()
        audio?.markAsFinished()
        writer = nil
        video = nil
        audio = nil
        let part = ReplayWindow.Part(file: out.outputURL, start: start.seconds, end: end.seconds)
        let finalized = DispatchSemaphore(value: 0)
        out.finishWriting { finalized.signal() }
        archive.submit(part, save: saving, finalized: {
            finalized.wait(timeout: .now() + 1) == .success && out.status == .completed
        }, report: { [weak self] seconds, note, failure in
            guard let self else { return }
            self.lock.lock()
            self.available = seconds
            if let note { self.note = note }
            self.lock.unlock()
            if let failure {
                self.queue.async {
                    if !self.stopped { self.fail(failure) }
                }
            }
        })
        saving = false
        return true
    }

    private func destination(_ dir: URL) throws {
        if photos { try Data().write(to: dir.appendingPathComponent("photos")) }
    }

    private func fail(_ message: String) {
        writer?.cancelWriting()
        writer = nil
        complete()
        update(message, failure: true)
    }

    private func complete() {
        stopped = true
        timer?.cancel()
        timer = nil
        samples = ReplayAudioQueue()
        let failure = archive.drain()
        if saving { update(archive.snapshot()) }
        if full, archive.reserved > 0 {
            try? Data().write(to: recording.appendingPathComponent("ready"), options: .atomic)
            update("Recording complete · return to Destinova to save")
        } else if full { try? fm.removeItem(at: recording) }
        else if !failed && note == "Buffering" { update("Replay buffer stopped") }
        if let failure { update(failure, failure: true) }
        if !secondary { try? fm.removeItem(at: request) }
        try? fm.removeItem(at: ring)
    }

    private func finish(on group: DispatchGroup) {
        queue.async(group: group) {
            // Forward a last pending save before the secondary writer stops.
            self.poll()
            self.portrait?.finish(on: group)
            guard !self.stopped else { return }
            if self.writer != nil {
                let end = CMTimeAdd(self.latest, self.frameDuration)
                guard self.finishPart(end: end) else { return }
            }
            self.complete()
        }
    }

    func stop() {
        let group = DispatchGroup()
        finish(on: group)
        _ = group.wait(timeout: .now() + .seconds(portrait == nil ? 2 : 4))
    }
}
#endif
