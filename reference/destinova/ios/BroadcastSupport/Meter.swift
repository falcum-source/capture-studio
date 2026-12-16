// One RTMP stream per ReplayKit process. Callbacks arrive on different queues.
public final class BroadcastMeter {
    public static let shared = BroadcastMeter()
    private let lock = NSLock()
    private var pending = 0, peak = 0, encoded = 0, failures = 0, muxed = 0
    private var videoBytes = 0, keyBytes = 0, largestInter = 0
    private var audioPTS: Double?, videoPTS: Double?
    private var lastKey: Double?
    private var keyInterval = 0.0
    private var quality = "default"

    private var lastSubmission: Double?
    private var lastForced = -Double.infinity
    private var requestedRecovery = false
    private var forced = 0

    public func recoverAfterUpload() {
        lock.lock()
        requestedRecovery = true
        lock.unlock()
    }

    func forceKeyframe(at time: Double) -> Bool {
        guard time.isFinite else { return false }
        lock.lock()
        defer { lastSubmission = time; lock.unlock() }
        let gap = time - (lastSubmission ?? time)
        guard gap > 0.12 || requestedRecovery else { return false }
        requestedRecovery = false
        // Avoid keyframe storms if ReplayKit stays at a very low frame rate.
        guard time - lastForced >= 0.75 else { return false }
        lastForced = time
        forced += 1
        return true
    }

    private var tap: ((CMSampleBuffer, Bool) -> Void)?

    public func setVideoTap(_ callback: ((CMSampleBuffer, Bool) -> Void)?) {
        lock.lock()
        tap = callback
        lock.unlock()
    }

    func copyVideo(_ sample: CMSampleBuffer, keyframe: Bool) {
        lock.lock()
        let callback = tap
        lock.unlock()
        callback?(sample, keyframe)
    }

    func preference(_ accepted: Bool) {
        lock.lock()
        quality = accepted ? "accepted" : "unsupported"
        lock.unlock()
    }

    func submit() {
        lock.lock()
        pending += 1
        peak = max(peak, pending)
        lock.unlock()
    }

    func finish(success: Bool) {
        lock.lock()
        pending = max(0, pending - 1)
        if success { encoded += 1 } else { failures += 1 }
        lock.unlock()
    }

    func audio(_ pts: Double) {
        lock.lock()
        audioPTS = pts
        lock.unlock()
    }

    func mux(keyframe: Bool, time: Double, bytes: Int, pts: Double? = nil) {
        lock.lock()
        muxed += 1
        videoBytes += bytes
        if let pts = pts { videoPTS = max(videoPTS ?? pts, pts) }
        if !keyframe { largestInter = max(largestInter, bytes) }
        if keyframe {
            keyBytes += bytes
            if let previous = lastKey, time > previous { keyInterval = time - previous }
            lastKey = time
        }
        lock.unlock()
    }

    public func report(seconds: Double) -> (text: String, issue: Bool) {
        lock.lock()
        defer {
            forced = 0
            encoded = 0
            failures = 0
            muxed = 0
            videoBytes = 0
            keyBytes = 0
            largestInter = 0
            audioPTS = nil
            videoPTS = nil
            peak = pending
            lock.unlock()
        }
        var issue = failures > 0
        let av: String
        if let a = audioPTS, let v = videoPTS {
            if abs(v - a) > 0.2 { issue = true }
            av = String(format: "mux video minus audio %+.0f ms", (v - a) * 1000)
        } else {
            av = "mux A/V unavailable"
        }
        let allocation = String(format: "keyframes %.0f%% of video bytes, largest inter %.0f KB",
                                Double(keyBytes) * 100 / Double(max(1, videoBytes)), Double(largestInter) / 1024)
        let text = String(format: "encoded %.1f fps, RTMP %.1f fps, video %.1f Mbit/s, failed %d, encoder pending %d peak %d, last key interval %.2f s, quality preference %@",
                      Double(encoded) / seconds, Double(muxed) / seconds, Double(videoBytes) * 8 / seconds / 1e6,
                      failures, pending, peak, keyInterval, quality)
            + " | " + allocation + ", recovery keys requested " + String(forced) + " | " + av
        return (text, issue)
    }
}

// Copy each payload byte directly to its final position in the network packet.
// A slice of Data need not start at index zero.
func broadcastChunks(header: Data, payload: Data, size: Int, continuation: Data) -> Data {
    let count = size > 0 && !payload.isEmpty ? (payload.count - 1) / size : 0
    var packet = Data(capacity: header.count + payload.count + count * continuation.count)
    packet.append(header)
    guard count > 0 else {
        packet.append(payload)
        return packet
    }
    payload.withUnsafeBytes { bytes in
        let base = bytes.bindMemory(to: UInt8.self).baseAddress!
        packet.append(base, count: size)
        var offset = size
        while offset < bytes.count {
            packet.append(continuation)
            let length = min(size, bytes.count - offset)
            packet.append(base + offset, count: length)
            offset += length
        }
    }
    return packet
}
