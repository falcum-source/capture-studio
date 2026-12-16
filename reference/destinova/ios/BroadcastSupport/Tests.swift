for fps in [30, 60] {
    var clock = BroadcastCadence()
    let period = 1.0 / Double(fps)
    var last: Double?
    for i in 0..<18_000 {
        let jitter = i.isMultiple(of: 2) ? -0.002 : 0.002
        let input = 3_000_000 + Double(i) * period * 1.001 + jitter
        let output = clock.accept(input, fps: fps)!
        precondition(abs(output - input) < 0.005)
        if let last = last { precondition(abs(output - last - period) < 0.0006) }
        last = output
        if i.isMultiple(of: 120) { _ = clock.report() }
    }
    precondition(clock.accept(.nan, fps: fps) == nil)
    precondition(clock.accept(42, fps: fps) == nil)
    let resume = last! + 1.5
    precondition(clock.accept(resume, fps: fps) == resume)
    precondition(clock.accept(resume, fps: fps) == nil)
    let report = clock.report()
    precondition(report.contains("input gaps 1") && report.contains("timestamps 3"))
    precondition(clock.report().contains("timestamps 0"))
    var faster = BroadcastCadence()
    let kept = (0..<1200).compactMap { faster.accept(Double($0) * period / 2, fps: fps) }
    precondition(kept.count == 600)
}

let meter = BroadcastMeter.shared
meter.submit()
meter.submit()
meter.finish(success: true)
meter.mux(keyframe: true, time: 100, bytes: 3_000_000)
meter.mux(keyframe: true, time: 102, bytes: 3_000_000)
let report = meter.report(seconds: 2).text
precondition(report.contains("encoded 0.5 fps, RTMP 1.0 fps, video 24.0 Mbit/s"))
precondition(report.contains("pending 1 peak 2, last key interval 2.00"))
meter.finish(success: false)
precondition(meter.report(seconds: 2).text.contains("failed 1, encoder pending 0 peak 1"))
for offset in [-33, 0, 17, 100] {
    let frame = CMSampleBuffer(presentationTimeStamp: Stamp(seconds: 3_000_000 + Double(offset) / 1000),
                               decodeTimeStamp: Stamp(seconds: 3_000_000))
    precondition(getCompositionTime(frame) == Int32(offset))
}
print("Broadcast cadence, counters and RTMP timestamps passed")

var queue = BroadcastBacklog()
precondition(!queue.stalled(bytes: 6_500_000, bitrate: 24_000_000))
precondition(!queue.stalled(bytes: 6_200_000, bitrate: 24_000_000))
precondition(!queue.stalled(bytes: 500, bitrate: 24_000_000))
precondition(!queue.stalled(bytes: 6_500_000, bitrate: 24_000_000))
precondition(queue.stalled(bytes: 7_000_000, bitrate: 24_000_000))

var motion = ScreenMotion()
motion.sample { _, _ in 12 }
motion.sample { _, _ in 12 }
motion.sample { _, _ in 112 }
let movement = motion.report()
precondition(movement.contains("1/2") && movement.contains("50.0/255"))
motion.sample { _, _ in 112 }
precondition(motion.report().contains("1/1"))

meter.audio(125)
meter.mux(keyframe: true, time: 125, bytes: 100, pts: 125.04)
meter.mux(keyframe: false, time: 125.02, bytes: 300, pts: 125.02)
let clocks = meter.report(seconds: 2).text
precondition(clocks.contains("+40 ms") && clocks.contains("keyframes 25%"))
precondition(meter.report(seconds: 2).text.contains("A/V unavailable"))

var readings = (0...1800).map(String.init)
readings[9] += " | incident"
let compacted = compactBroadcast(readings)
precondition(compacted.count < 1500 && compacted[0] == "0" && compacted[1] == "1")
precondition(compacted.contains(readings[9]) && compacted.suffix(900) == readings.suffix(900))
print("Upload recovery, screen motion, A/V timing, bitrate allocation and history passed")

meter.audio(30)
meter.mux(keyframe: false, time: 30.3, bytes: 42, pts: 30.3)
precondition(meter.report(seconds: 2).issue)
precondition(!meter.report(seconds: 2).issue)

// The observed long gap should force a single keyframe. Ordinary 60 Hz
// jitter and the 83 ms gap in the badge animation should not create a burst.
precondition(!meter.forceKeyframe(at: 100))
precondition(!meter.forceKeyframe(at: 100.083))
precondition(meter.forceKeyframe(at: 100.966))
precondition(!meter.forceKeyframe(at: 100.983))
var upload = BroadcastBacklog()
for bytes: Int64 in [0, 1_502_208, 5_064_704, 7_750_656, 6_896_640, 0] {
    precondition(!upload.stalled(bytes: bytes, bitrate: 24_000_000))
    if upload.recovered { meter.recoverAfterUpload() }
}
precondition(upload.recovered)
precondition(!meter.forceKeyframe(at: 101.2))
precondition(!meter.forceKeyframe(at: 101.4))
precondition(!meter.forceKeyframe(at: 101.6))
precondition(!meter.forceKeyframe(at: 101.7))
meter.recoverAfterUpload()
precondition(meter.forceKeyframe(at: 101.75))
precondition(!meter.forceKeyframe(at: 101.767))
precondition(!upload.stalled(bytes: 0, bitrate: 24_000_000) && !upload.recovered)

var game = ScreenMotion()
game.sample { _, _ in 10 }
game.sample { _, _ in 240 }
precondition(!game.moving)
for _ in 0..<20 { game.sample { _, _ in 240 } }
for n in 0..<15 { game.sample { _, _ in n.isMultiple(of: 2) ? 228 : 240 } }
precondition(game.moving)
_ = game.report()
game.sample { _, _ in 228 }
precondition(game.moving)
for _ in 0..<12 { game.sample { _, _ in 228 } }
precondition(!game.moving)
print("Motion hysteresis and build 1839 capture and upload trace passed")


let sample = CMSampleBuffer(presentationTimeStamp: Stamp(seconds: 4), decodeTimeStamp: Stamp(seconds: 3.9))
var copies = 0
meter.setVideoTap { frame, key in
    precondition(key && frame.presentationTimeStamp == sample.presentationTimeStamp)
    copies += 1
}
meter.copyVideo(sample, keyframe: true)
meter.setVideoTap(nil)
meter.copyVideo(sample, keyframe: false)
precondition(copies == 1)
print("Video comparison tap passed")

// Exercise the actual on-disk retention primitive. A saved replay and a full
// recording must both outlive deletion of the rolling buffer.
func testReplay() throws {
    let fm = FileManager.default
    let dir = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try fm.createDirectory(at: dir, withIntermediateDirectories: false)
    defer { try? fm.removeItem(at: dir) }
    for duration in [0, 15, 30, 60, 120, 180, 300, 600] {
        var window = ReplayWindow(duration: Double(duration))
        var previous = 0.0
        for n in 1...400 {
            let time = previous + (n.isMultiple(of: 3) ? 1.75 : 2)
            let file = dir.appendingPathComponent("part-\(duration)-\(n)")
            if duration == 15 { try Data([UInt8(n % 256)]).write(to: file) }
            if duration == 15 && n == 1 {
                try fm.linkItem(at: file, to: dir.appendingPathComponent("full"))
            }
            for expired in window.add(.init(file: file, start: previous, end: time)) {
                if duration == 15 { try fm.removeItem(at: expired) }
            }
            if duration == 15 && n == 6 {
                for part in window.parts {
                    try fm.linkItem(at: part.file, to: dir.appendingPathComponent("saved-" + part.file.lastPathComponent))
                }
            }
            precondition(window.seconds == min(duration, Int(time)))
            if duration == 0 { precondition(window.parts.isEmpty) }
            else {
                precondition(window.parts.first!.end > time - Double(duration))
                precondition(window.parts.first!.start <= max(0, time - Double(duration)))
            }
            previous = time
        }
    }
    let full = try Data(contentsOf: dir.appendingPathComponent("full"))
    let saved = try Data(contentsOf: dir.appendingPathComponent("saved-part-15-1"))
    precondition(full == saved && saved == Data([1]))
    precondition(!fm.fileExists(atPath: dir.appendingPathComponent("part-15-1").path))
}
try testReplay()
print("Replay durations, keyframe boundaries, disk eviction and simultaneous saves passed")

for hd in [true, false] {
    let profile = VerticalProfile(hd: hd)
    precondition(profile.width == (hd ? 1080 : 720))
    precondition(profile.width * 16 == profile.height * 9)
    precondition(profile.bitrate == (hd ? 12_000_000 : 6_000_000))
    var clock = BroadcastCadence()
    let frames = (0..<120).compactMap { clock.accept(100 + Double($0) / 60, fps: profile.fps) }
    precondition(frames.count == (hd ? 120 : 60))
}
print("Vertical 1080p60 and 720p30 dimensions, bitrate and cadence passed")

// Compare with the original split + concatenate path for small audio messages,
// exact multiples of the chunk size, large keyframes and all basic header sizes.
for size in [128, 8192] {
    for header in [8, 12, 16] {
        for n in [0, 1, size - 1, size, size + 1, 2 * size, 127 * size + 17] {
            let bytes = Data((0..<(header + n)).map { UInt8(truncatingIfNeeded: $0) })
            for continuation in [Data([0xc5]), Data([0xc0, 9]), Data([0xc1, 1, 2])] {
                var old = Data(bytes.prefix(header + size))
                for i in stride(from: header + size, to: bytes.count, by: size) {
                    old.append(continuation)
                    old.append(bytes.subdata(in: i..<min(i + size, bytes.count)))
                }
                precondition(broadcastChunks(header: bytes.prefix(header), payload: bytes.dropFirst(header),
                                              size: size, continuation: continuation) == old)
            }
        }
    }
}
print("RTMP packet byte equivalence passed")

var samples = ReplayAudioQueue<Int>()
var expected: [Int] = []
for i in 0..<10_000 {
    samples.append(i)
    expected.append(i)
    if expected.count > 64 { expected.removeFirst() }
    if i % 3 == 0 {
        precondition(samples.first == expected.first)
        samples.removeFirst()
        expected.removeFirst()
    }
}
while !expected.isEmpty {
    precondition(samples.first == expected.removeFirst())
    samples.removeFirst()
}
precondition(samples.first == nil)
print("Audio buffer wrap, eviction and drain passed")

// Reusing the scratch array must leave silence on a microphone underrun.
var voice = [Float](repeating: 999, count: 8)
var cursor = 47998.0
VoiceRing.read(&voice, written: 48003, readAt: &cursor, step: 1, cushion: 4) { Float($0 + 1) }
precondition(voice == [47999, 48000, 1, 0, 0, 0, 0, 0])
// Dry: it waits (a negative cursor) until four samples are there again, then carries on where it stopped.
precondition(cursor == -48002)
VoiceRing.read(&voice, written: 48003, readAt: &cursor, step: 1, cushion: 4) { Float($0 + 1) }
precondition(voice.allSatisfy { $0 == 0 } && cursor == -48002)
VoiceRing.read(&voice, written: 48008, readAt: &cursor, step: 0.5, cushion: 4) { Float($0) }
precondition(voice == [1, 1.5, 2, 2.5, 3, 3.5, 4, 4.5] && cursor == 48005)
print("Microphone ring wrap, silence and resampling passed")

// Hold completion open to simulate a slow storage device. The writer must
// remain free while the pending movie and its save finish in order.
func testArchive() throws {
    let fm = FileManager.default
    let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    let recording = root.appendingPathComponent("Recording")
    try fm.createDirectory(at: recording, withIntermediateDirectories: true)
    defer { try? fm.removeItem(at: root) }
    let archive = ReplayArchive(root: root, recording: recording, duration: 4, photos: true, secondary: false)
    let gate = DispatchSemaphore(value: 0)
    var reports = [Int]()
    for i in 0..<4 {
        let file = root.appendingPathComponent("\(i).mov")
        try Data([UInt8(i)]).write(to: file)
        let part = ReplayWindow.Part(file: file, start: Double(i * 2), end: Double(i * 2 + 2))
        archive.submit(part, save: i == 1, finalized: {
            i != 1 || gate.wait(timeout: .now() + 2) == .success
        }, report: { seconds, note, failure in
            precondition(failure == nil && (note != nil) == (i == 1))
            reports.append(seconds)
        })
        if i == 1 {
            let entries = try fm.contentsOfDirectory(atPath: root.path)
            precondition(!entries.contains { $0.hasPrefix("Replay-") })
            gate.signal()
        }
        precondition(archive.drain() == nil)
    }
    precondition(reports == [2, 4, 4, 4] && archive.reserved == 4)
    let dirs = try fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)
    let saved = dirs.first { $0.lastPathComponent.hasPrefix("Replay-") }!
    let contents = try fm.contentsOfDirectory(atPath: saved.path)
    precondition(Set(contents) == ["ready", "photos", "0.mov", "1.mov"])
    for i in 0...1 {
        let file = "\(i).mov"
        precondition(!fm.fileExists(atPath: root.appendingPathComponent(file).path))
        let data = try Data(contentsOf: saved.appendingPathComponent(file))
        let original = try Data(contentsOf: recording.appendingPathComponent(file))
        precondition(data == original && data == Data([UInt8(i)]))
    }
    let broken = ReplayWindow.Part(file: root.appendingPathComponent("broken.mov"), start: 8, end: 10)
    archive.submit(broken, save: true, finalized: { false }, report: { _, _, failure in
        precondition(failure != nil)
    })
    precondition(archive.drain() != nil)
    let afterFailure = try fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)
    let fallback = afterFailure.first { $0 != saved && $0.lastPathComponent.hasPrefix("Replay-") }!
    let retained = try fm.contentsOfDirectory(atPath: fallback.path)
    precondition(Set(retained) == ["ready", "photos", "2.mov", "3.mov"])
}
try testArchive()
print("Nonblocking rollover, ordered saves, eviction and finalization failure passed")

for type in [RTMPChunkType.zero, .one, .two, .three] {
    for id: UInt16 in [5, 65, 320] {
        for timestamp: UInt32 in [0, 17, 0xFFFFFF, 0x1000000] {
            for length in [0, 128, 129, 16384, 32769] {
                let message = RTMPMessage()
                message.timestamp = timestamp
                message.payload = Data((0..<length).map { UInt8(truncatingIfNeeded: $0) })
                let packet = RTMPChunk(type: type, streamId: id, message: message).broadcastPacket(128)
                let bytes = message.length
                let reference = RTMPChunk(type: type, streamId: id, message: message).split(128)
                precondition(bytes == message.length)
                precondition(packet == reference.reduce(into: Data()) { $0.append($1) })
            }
        }
    }
}
print("Patched RTMP serializer matches HaishinKit chunk boundaries and length accounting")

// Exercise every PCM16 value in both channels, including negative full scale.
let pcmValues = (Int(Int16.min)...Int(Int16.max)).map { Int16($0) }
var bigEndianPCM = pcmValues.map { $0.bigEndian }
bigEndianPCM.withUnsafeMutableBufferPointer {
    VoiceRing.swapStereo($0.baseAddress!, frames: $0.count / 2)
}
precondition(bigEndianPCM == pcmValues.map { Int16(Float($0)) })

// The reader against a plain per-sample one: skipping ahead, waiting for the cushion and running dry.
for end in [0, 1, 47999, 48000, 48001, 50000, 96005] {
    for lag in [-1.0, 0, 1, 1.5, 2, 3, 481, 3839, 3840, 13440, 13441] {
        for held in [false, true] {
            let start = Double(end) - lag
            guard start >= 0 else { continue }
            var position = held ? -start - 1 : start
            var reference = start, waiting = held
            if reference > Double(end) || Double(end) - reference > VoiceRing.cushion + VoiceRing.slack {
                reference = max(0, Double(end) - VoiceRing.cushion)
                waiting = true
            }
            if waiting && Double(end) - reference >= VoiceRing.cushion { waiting = false }
            var actual = [Float](repeating: -1, count: 1024)
            VoiceRing.read(&actual, written: UInt64(end), readAt: &position, step: 1, cushion: VoiceRing.cushion) { Float($0 + 1) }
            func at(_ i: Int) -> Float { Float((i + VoiceRing.ring) % VoiceRing.ring + 1) }
            for sample in actual {
                if waiting || reference + 2 >= Double(end) {
                    waiting = true
                    precondition(sample == 0)
                } else {
                    let whole = Int(reference), f = Float(reference - Double(whole))
                    precondition(sample == VoiceRing.hermite(at(whole - 1), at(whole), at(whole + 1), at(whole + 2), f))
                    reference += 1
                }
            }
            precondition(position == (waiting ? -reference - 1 : reference))
        }
    }
}
print("PCM16 byte order and microphone reader equivalence passed")

func testCameraSharing() {
    var registry = CameraInset.Registry()
    func inset(_ rect: [Int], vertical: Bool = false, view: String = "cam", password: String = "a") -> CameraInset? {
        let canvas = vertical ? CGSize(width: 1080, height: 1920) : CGSize(width: 1920, height: 1080)
        return CameraInset(config: ["view": view, "password": password, "rect": rect.map { NSNumber(value: $0) }],
                           canvas: canvas, registry: &registry)
    }
    precondition(inset([1920, 0, 320, 180]) == nil)
    precondition(inset([-320, 0, 320, 180]) == nil)
    precondition(inset([0, 1920, 320, 180], vertical: true) == nil)
    precondition(inset([0, 0, -1, 180]) == nil)
    precondition(registry.sources.isEmpty && registry.resizes.isEmpty)
    let wide = inset([40, 100, 320, 180])!
    let tall = inset([-10, 1700, 320, 180], vertical: true)!
    precondition(wide.source === tall.source && wide.resize === tall.resize)
    precondition(wide.layer(context: CIContext())?.origin == CGPoint(x: 40, y: 800))
    precondition(tall.layer(context: CIContext())?.origin == CGPoint(x: -10, y: 40))
    let changed = inset([40, 100, 321, 180])!
    precondition(changed.source === wide.source && changed.resize !== wide.resize)
    let other = inset([40, 100, 320, 180], password: "b")!
    precondition(other.source !== wide.source && other.resize !== wide.resize)
    let different = inset([40, 100, 320, 180], view: "cam2")!
    precondition(different.source !== wide.source && different.resize !== wide.resize)
    precondition(registry.sources.count == 3 && registry.resizes.count == 4)
}
testCameraSharing()
print("Shared camera resize, credentials, placement and offscreen culling passed")

let retryStart = DispatchTime.now()
for (index, seconds) in [2, 4, 8, 8, 8].enumerated() {
    let deadline = verticalRetryDeadline(attempt: index + 1, now: retryStart)
    precondition(deadline == retryStart + .seconds(seconds))
}
print("Vertical retry deadlines passed")

let demand = VerticalDemand()
for publishing in [false, true, false, true, false] {
    demand.setPublishing(publishing)
    for _ in 0..<120 {
        precondition(demand.shouldRender(replay: true))
        precondition(demand.shouldRender(replay: false) == publishing)
    }
    precondition(demand.takeSyncRequest() == publishing)
    precondition(!demand.takeSyncRequest())
}
print("Vertical live-only pause, replay continuity and reconnect keyframes passed")
