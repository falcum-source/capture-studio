// Destinova's screen sharing on the iPhone: started from the system's "Start Broadcast" sheet (the app's share
// button opens it), this extension gets the whole screen from iOS and hands each frame to the app over a socket in
// the shared app group, where flutter_webrtc picks it up and LiveKit sends it into the call.
// From LiveKit's Flutter example (Apache 2.0).
//
// It also streams to Twitch, YouTube or another RTMP server (StreamOut below), when the app asked for that just before
// the sheet opened (Settings → Stream to Twitch or YouTube): then nothing goes to the app or the call.

import AVFoundation
import CoreImage
import ImageIO
import CoreMedia
import ImageIO
import Darwin
// Only in test builds for now (ios/Podfile): without it, the streaming below is left out.
#if canImport(HaishinKit)
import CommonCrypto
import CryptoKit
import HaishinKit
import Metal
// Live cameras from VDO.Ninja on the stream (StreamCamera).
import WebRTC
#endif
// RNNoise for the extension's own microphone on a stream (native/stream_denoise.h).
#if canImport(DestinovaStreamDenoise)
import DestinovaStreamDenoise
#endif
import Network
import ReplayKit
import UIKit
import OSLog
import VideoToolbox

let broadcastLogger = OSLog(subsystem: "com.destinovacall.app.broadcast", category: "Broadcast")

private enum Constants {
    // The app group the app and this extension share (also RTCAppGroupIdentifier in the app's Info.plist and both
    // .entitlements files).
    static let appGroupIdentifier = "group.com.destinovacall.app"
}

class SampleHandler: RPBroadcastSampleHandler {

    private var clientConnection: SocketConnection?
    private let connectQueue = DispatchQueue(label: "broadcast.connectTimer")
    private var connectTimer: DispatchSourceTimer?
    private var uploader: SampleUploader?
    private var appSound: AppSound?
    // Set while this broadcast is a stream to Twitch or YouTube instead of a screen shared in a call.
    private var streamOut: StreamOut?
    // Set while this broadcast goes to your own PC ("Connect to PC", PhoneLink below) instead of a call.
    private var phoneLink: PhoneLink?

    var socketFilePath: String {
        let sharedContainer = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: Constants.appGroupIdentifier)
        return sharedContainer?.appendingPathComponent("rtc_SSFD").path ?? ""
    }

    override init() {
        super.init()
        if let connection = SocketConnection(filePath: socketFilePath) {
            clientConnection = connection
            setupConnection()
            uploader = SampleUploader(connection: connection)
        }
        os_log(.debug, log: broadcastLogger, "%{public}s", socketFilePath)
        if let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: Constants.appGroupIdentifier) {
            appSound = AppSound(path: container.appendingPathComponent("screen_sound").path)
        }
    }

    override func broadcastStarted(withSetupInfo setupInfo: [String: NSObject]?) {
        if let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: Constants.appGroupIdentifier),
           let link = PhoneLink.armed(in: container) {
            phoneLink = link
            link.onEnd = { [weak self] message in
                self?.finishBroadcastWithError(NSError(domain: RPRecordingErrorDomain, code: 10002, userInfo: [NSLocalizedDescriptionKey: message]))
            }
            listenForStop()
            link.start()
            return
        }
        if let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: Constants.appGroupIdentifier),
           let out = StreamOut.armed(in: container) {
            streamOut = out
            out.onEnd = { [weak self] message in
                self?.finishBroadcastWithError(NSError(domain: RPRecordingErrorDomain, code: 10002, userInfo: [NSLocalizedDescriptionKey: message]))
            }
            listenForStop()
            out.start()
            return
        }
        DarwinNotificationCenter.shared.postNotification(.broadcastStarted)
        listenForStop()
        openConnection()
    }

    override func broadcastFinished() {
        cancelConnectionAttempts()
        CFNotificationCenterRemoveEveryObserver(CFNotificationCenterGetDarwinNotifyCenter(),
                                                Unmanaged.passUnretained(self).toOpaque())
        if let out = streamOut {
            out.stop()
            return
        }
        if let link = phoneLink {
            link.stop()
            return
        }
        DarwinNotificationCenter.shared.postNotification(.broadcastStopped)
        clientConnection?.close()
    }

    override func processSampleBuffer(_ sampleBuffer: CMSampleBuffer, with sampleBufferType: RPSampleBufferType) {
        if let out = streamOut {
            out.append(sampleBuffer, type: sampleBufferType)
            return
        }
        if let link = phoneLink {
            link.append(sampleBuffer, type: sampleBufferType)
            return
        }
        switch sampleBufferType {
        case RPSampleBufferType.video:
            uploader?.send(sample: sampleBuffer)
        case RPSampleBufferType.audioApp:
            appSound?.write(sampleBuffer)
        default:
            break
        }
    }
}

private extension SampleHandler {

    func setupConnection() {
        clientConnection?.didClose = { [weak self] error in
            os_log(.debug, log: broadcastLogger, "client connection did close \(String(describing: error))")
            self?.stop(error)
        }
    }

    func stop(_ error: Error?) {
        cancelConnectionAttempts()
        if let out = streamOut {
            // The app's Stop button while streaming to Twitch or YouTube.
            out.stop()
            finishBroadcastWithError(NSError(domain: RPRecordingErrorDomain, code: 10001, userInfo: [NSLocalizedDescriptionKey: "Streaming stopped"]))
            return
        }
        if let link = phoneLink {
            // The app's Disconnect button.
            link.stop()
            finishBroadcastWithError(NSError(domain: RPRecordingErrorDomain, code: 10001, userInfo: [NSLocalizedDescriptionKey: "Disconnected from your PC"]))
            return
        }
        if let error = error {
            finishBroadcastWithError(error)
        } else {
            // iOS shows this when sharing ends from the app (Stop, or leaving the call).
            let stopped = NSError(domain: RPRecordingErrorDomain, code: 10001, userInfo: [NSLocalizedDescriptionKey: "Screen sharing stopped"])
            finishBroadcastWithError(stopped)
        }
    }

    // The app's Stop button (LiveKit's BroadcastManager.requestStop).
    func listenForStop() {
        let observer = Unmanaged.passUnretained(self).toOpaque()
        CFNotificationCenterAddObserver(
            CFNotificationCenterGetDarwinNotifyCenter(), observer,
            { _, observer, _, _, _ in
                guard let observer = observer else { return }
                Unmanaged<SampleHandler>.fromOpaque(observer).takeUnretainedValue().stop(nil)
            },
            DarwinNotification.broadcastRequestStop.rawValue as CFString, nil, .deliverImmediately)
        #if canImport(HaishinKit)
        guard streamOut != nil else { return }
        CFNotificationCenterAddObserver(
            CFNotificationCenterGetDarwinNotifyCenter(), observer,
            { _, observer, _, _, _ in
                guard let observer else { return }
                let handler = Unmanaged<SampleHandler>.fromOpaque(observer).takeUnretainedValue()
                handler.streamOut?.checkReplayRequest()
            },
            "com.destinovacall.app.saveReplay" as CFString, nil, .deliverImmediately)
        #endif
    }

    // A cancelled share can finish before the app creates its socket. Keep retries owned
    // by this broadcast and serialize cancellation with open so no late attempt reopens it.
    func cancelConnectionAttempts() {
        connectQueue.sync {
            connectTimer?.cancel()
            connectTimer = nil
        }
    }

    func openConnection() {
        guard clientConnection != nil else { return }
        connectQueue.sync {
            let timer = DispatchSource.makeTimerSource(queue: connectQueue)
            connectTimer = timer
            timer.schedule(deadline: .now(), repeating: .milliseconds(100), leeway: .milliseconds(500))
            timer.setEventHandler { [weak self] in
                guard let self, self.connectTimer != nil, self.clientConnection?.open() == true else { return }
                self.connectTimer?.cancel()
                self.connectTimer = nil
            }
            timer.resume()
        }
    }
}

#if canImport(DestinovaBroadcastAudio)
import DestinovaBroadcastAudio

// Borrow ReplayKit's audio only while the list is valid. Other channel layouts
// and incomplete buffers still go through the Swift reader.
private func withBroadcastPCM(_ sample: CMSampleBuffer, _ use: (inout BroadcastPCM, Double) -> Void) -> Bool {
    guard let description = CMSampleBufferGetFormatDescription(sample),
          let format = CMAudioFormatDescriptionGetStreamBasicDescription(description)?.pointee,
          format.mFormatID == kAudioFormatLinearPCM, format.mSampleRate >= 1, format.mSampleRate.isFinite,
          format.mChannelsPerFrame == 1 || format.mChannelsPerFrame == 2 else { return false }
    let frames = CMSampleBufferGetNumSamples(sample)
    let flags = format.mFormatFlags
    let floating = flags & kAudioFormatFlagIsFloat != 0
    let planar = flags & kAudioFormatFlagIsNonInterleaved != 0
    let stereo = format.mChannelsPerFrame == 2
    let bytes = floating ? 4 : 2
    let stride = stereo && !planar ? bytes * 2 : bytes
    guard frames > 0, format.mBitsPerChannel == bytes * 8 else { return false }
    var used = false
    do {
        try sample.withAudioBufferList { list, _ in
            guard let first = list.first, let data = first.mData,
                  frames <= Int(first.mDataByteSize) / stride else { return }
            let left = data.assumingMemoryBound(to: UInt8.self)
            var right: UnsafePointer<UInt8>?
            if stereo {
                if planar {
                    guard list.count > 1, let other = list[1].mData,
                          frames <= Int(list[1].mDataByteSize) / bytes else { return }
                    right = UnsafePointer(other.assumingMemoryBound(to: UInt8.self))
                } else {
                    right = UnsafePointer(left + bytes)
                }
            }
            var input = BroadcastPCM(left: UnsafePointer(left), right: right, stride: stride,
                                     frames: frames, floating: floating ? 1 : 0,
                                     bigEndian: flags & kAudioFormatFlagIsBigEndian != 0 ? 1 : 0)
            use(&input, format.mSampleRate)
            used = true
        }
    } catch { return used }
    return used
}
#endif

/// The sound of the apps on screen (games, videos, music), handed to the app to go out with the shared screen: in a
/// file both map in the shared app group (read by ScreenSoundMixer in app/ios/Runner/MicCleanup.m). Its layout: the
/// count of samples written so far (a 64-bit number, set after the samples), then a ring of `ring` samples: mono,
/// 48 kHz, 16-bit values held as floats (as the voice engine's). iOS gives everything the phone plays, the voices in
/// the call too: the app takes those out again before it sends this on (native/screen_echo.h).
final class AppSound {
    private static let rate = 48000.0
    private static let ring = 48000
    private static let size = MemoryLayout<UInt64>.size + ring * MemoryLayout<Float>.size

    private let map: UnsafeMutableRawPointer
    private var written: UInt64
    private var last: Float = 0
    private var phase = 0.0
    private var mono: [Float] = []

    init?(path: String) {
        let fd = open(path, O_RDWR | O_CREAT, 0o644)
        guard fd >= 0 else { return nil }
        defer { close(fd) }
        guard ftruncate(fd, off_t(AppSound.size)) == 0 else { return nil }
        guard let m = mmap(nil, AppSound.size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0),
              m != UnsafeMutableRawPointer(bitPattern: -1) else { return nil }
        map = m
        written = m.load(as: UInt64.self)
    }

    deinit {
        munmap(map, AppSound.size)
    }

    func write(_ sampleBuffer: CMSampleBuffer) {
        #if canImport(DestinovaBroadcastAudio)
        if withBroadcastPCM(sampleBuffer, { pcm, rate in
            let ring = (map + MemoryLayout<UInt64>.size).assumingMemoryBound(to: Float.self)
            written = broadcast_write(&pcm, ring, written, rate / AppSound.rate, &phase, &last)
            OSMemoryBarrier()
            map.storeBytes(of: written, as: UInt64.self)
        }) { return }
        #endif
        guard let description = CMSampleBufferGetFormatDescription(sampleBuffer),
              let format = CMAudioFormatDescriptionGetStreamBasicDescription(description)?.pointee,
              format.mFormatID == kAudioFormatLinearPCM, format.mSampleRate > 0 else { return }
        let frames = CMSampleBufferGetNumSamples(sampleBuffer)
        guard frames > 0 else { return }
        let isFloat = format.mFormatFlags & kAudioFormatFlagIsFloat != 0
        let bigEndian = format.mFormatFlags & kAudioFormatFlagIsBigEndian != 0
        let separate = format.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0
        let channels = max(1, Int(format.mChannelsPerFrame))
        let bits = Int(format.mBitsPerChannel)
        guard (isFloat && bits == 32) || (!isFloat && bits == 16) else { return }

        // Mono, as 16-bit values held as floats.
        mono.removeAll(keepingCapacity: true)
        mono.reserveCapacity(frames)
        do {
            try sampleBuffer.withAudioBufferList { list, _ in
                func sample(_ buffer: AudioBuffer, _ index: Int) -> Float {
                    guard let data = buffer.mData else { return 0 }
                    if isFloat {
                        guard index < Int(buffer.mDataByteSize) / 4 else { return 0 }
                        var raw = data.loadUnaligned(fromByteOffset: index * 4, as: UInt32.self)
                        if bigEndian { raw = raw.byteSwapped }
                        return Float(bitPattern: raw) * 32768
                    }
                    guard index < Int(buffer.mDataByteSize) / 2 else { return 0 }
                    var raw = data.loadUnaligned(fromByteOffset: index * 2, as: UInt16.self)
                    if bigEndian { raw = raw.byteSwapped }
                    return Float(Int16(bitPattern: raw))
                }
                for i in 0..<frames {
                    var sum: Float = 0
                    for c in 0..<channels {
                        if separate {
                            guard c < list.count else { break }
                            sum += sample(list[c], i)
                        } else {
                            guard let first = list.first else { break }
                            sum += sample(first, i * channels + c)
                        }
                    }
                    mono.append(sum / Float(channels))
                }
            }
        } catch {
            return
        }

        // To 48 kHz (straight lines between samples), into the ring.
        let ring = (map + MemoryLayout<UInt64>.size).assumingMemoryBound(to: Float.self)
        let step = format.mSampleRate / AppSound.rate
        let count = Double(mono.count)
        var t = phase
        while t < count {
            let i = Int(t)
            let f = Float(t - Double(i))
            let a = i == 0 ? last : mono[i - 1]
            let b = mono[i]
            ring[Int(written % UInt64(AppSound.ring))] = a + (b - a) * f
            written += 1
            t += step
        }
        phase = t - count
        last = mono.last ?? last
        // The samples first, then the count that says they're there.
        OSMemoryBarrier()
        map.storeBytes(of: written, as: UInt64.self)
    }
}

// One encoder per connection. Only the serial encode queue touches the session.
// Every IDR carries its parameter sets so rotation and reconnects are self-contained.
private final class LinkVideoEncoder {
    private var session: VTCompressionSession?
    private var width = 0
    private var height = 0
    private let context = CIContext(options: [.cacheIntermediates: false])
    private let color = CGColorSpace(name: CGColorSpace.sRGB)!

    deinit { if let session { VTCompressionSessionInvalidate(session) } }

    private func prepare(_ w: Int, _ h: Int, cable: Bool) -> Bool {
        if let old = session {
            if w == width && h == height { return true }
            VTCompressionSessionCompleteFrames(old, untilPresentationTimeStamp: .invalid)
            VTCompressionSessionInvalidate(old)
            session = nil
        }
        let attributes: [String: Any] = [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            kCVPixelBufferIOSurfacePropertiesKey as String: [String: Any](),
            kCVPixelBufferMetalCompatibilityKey as String: true
        ]
        var spec: CFDictionary?
        if #available(iOS 17.4, *) {
            spec = [kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder as String: true] as CFDictionary
        }
        var made: VTCompressionSession?
        let status = VTCompressionSessionCreate(allocator: kCFAllocatorDefault,
            width: Int32(w), height: Int32(h), codecType: kCMVideoCodecType_H264,
            encoderSpecification: spec, imageBufferAttributes: attributes as CFDictionary,
            compressedDataAllocator: nil, outputCallback: nil, refcon: nil, compressionSessionOut: &made)
        guard status == noErr, let made else { return false }
        let settings: [String: Any] = [
            kVTCompressionPropertyKey_RealTime as String: true,
            kVTCompressionPropertyKey_AllowFrameReordering as String: false,
            kVTCompressionPropertyKey_ProfileLevel as String: kVTProfileLevel_H264_High_AutoLevel,
            kVTCompressionPropertyKey_ExpectedFrameRate as String: 60,
            kVTCompressionPropertyKey_AverageBitRate as String: cable ? 32_000_000 : 22_000_000,
            kVTCompressionPropertyKey_MaxKeyFrameInterval as String: 60,
            kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration as String: 1
        ]
        guard VTSessionSetProperties(made, propertyDictionary: settings as CFDictionary) == noErr,
              VTCompressionSessionPrepareToEncodeFrames(made) == noErr else {
            VTCompressionSessionInvalidate(made)
            return false
        }
        session = made
        width = w
        height = h
        return true
    }

    func encode(_ image: CIImage, time: CMTime, cable: Bool, output: @escaping (Data?) -> Void) {
        // Preserve the full screen. A 4:3 iPad becomes 1440x1080, a 16:9 screen 1920x1080.
        let size = image.extent.size
        guard size.width > 0, size.height > 0 else { output(nil); return }
        // Wider phones keep 1080 on the short side without cropping the game.
        let scale = min(1, 2560 / max(size.width, size.height), 1080 / min(size.width, size.height))
        let w = max(2, Int(size.width * scale / 2) * 2)
        let h = max(2, Int(size.height * scale / 2) * 2)
        guard prepare(w, h, cable: cable), let session,
              let pool = VTCompressionSessionGetPixelBufferPool(session) else { output(nil); return }
        var pixel: CVPixelBuffer?
        guard CVPixelBufferPoolCreatePixelBuffer(nil, pool, &pixel) == kCVReturnSuccess, let pixel else {
            output(nil)
            return
        }
        let scaled = image.transformed(by: CGAffineTransform(translationX: -image.extent.minX, y: -image.extent.minY))
            .transformed(by: CGAffineTransform(scaleX: CGFloat(w) / size.width, y: CGFloat(h) / size.height))
        context.render(scaled, to: pixel, bounds: CGRect(x: 0, y: 0, width: w, height: h), colorSpace: color)
        let result = VTCompressionSessionEncodeFrame(session, imageBuffer: pixel,
            presentationTimeStamp: time, duration: CMTime(value: 1, timescale: 60),
            frameProperties: nil, infoFlagsOut: nil, outputHandler: { status, _, sample in
                guard status == noErr, let sample else { output(nil); return }
                output(LinkVideoEncoder.packet(sample))
            })
        if result != noErr { output(nil) }
    }

    // VideoToolbox writes length-prefixed NAL units. The receiver takes Annex B access units.
    private static func packet(_ sample: CMSampleBuffer) -> Data? {
        guard let format = CMSampleBufferGetFormatDescription(sample),
              let block = CMSampleBufferGetDataBuffer(sample) else { return nil }
        let length = CMBlockBufferGetDataLength(block)
        guard length >= 5, length < 16 * 1024 * 1024 else { return nil }
        let prefix: [UInt8] = [0, 0, 0, 1]
        var result = Data(capacity: length + 128)
        let attachments = sample.sampleAttachments
        if attachments.isEmpty || attachments[0][.notSync] == nil {
            for i in 0...1 {
                var bytes: UnsafePointer<UInt8>?
                var size = 0
                var header: Int32 = 0
                guard CMVideoFormatDescriptionGetH264ParameterSetAtIndex(format, parameterSetIndex: i,
                    parameterSetPointerOut: &bytes, parameterSetSizeOut: &size,
                    parameterSetCountOut: nil, nalUnitHeaderLengthOut: &header) == noErr,
                    let bytes, header == 4 else { return nil }
                result.append(contentsOf: prefix)
                result.append(bytes, count: size)
            }
        }
        var data = Data(count: length)
        let copied = data.withUnsafeMutableBytes { (bytes: UnsafeMutableRawBufferPointer) in
            CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: length, destination: bytes.baseAddress!)
        }
        guard copied == noErr else { return nil }
        var index = 0
        while index < length {
            guard index + 4 <= length else { return nil }
            let count = data[index..<(index + 4)].reduce(0) { ($0 << 8) | Int($1) }
            guard count > 0, count <= length - index - 4 else { return nil }
            data.replaceSubrange(index..<(index + 4), with: prefix)
            index += 4 + count
        }
        result.append(data)
        return result
    }
}

/// "Connect to PC" (lib/phone_link.dart): this broadcast goes to the Destinova app on your own PC, straight over the
/// Wi-Fi or a USB cable, instead of into a call. The extension listens on [port] (every address, the phone's own one
/// included: over a cable, the PC's Apple Devices service connects to that one through the cable), takes one PC at a
/// time, and only one that first sends the one-time key the app passed to it through our server.
///
/// What goes over the connection, after the PC's hello ("DLK1", 1 byte: bit 0 Wi-Fi, bit 1 H.264, then the 32-byte key):
/// messages of 1 byte type, 4 bytes length (big-endian), then the content:
///   1: the screen as a JPEG, 2: sound (4 bytes sample rate, 1 byte channels, then 16-bit little-endian samples,
///   interleaved), 3: JSON {screen, sound, width, height}, 4: nothing (every two seconds, so the PC sees it's alive).
///   5: one H.264 Annex B access unit. Old PCs still receive type 1.
final class PhoneLink {
    static let port: UInt16 = 47823

    private let key: Data
    private let screen: Bool
    private let sound: Bool
    private let statusFile: URL
    private let queue = DispatchQueue(label: "com.destinovacall.app.broadcast.link")
    private let encodeQueue = DispatchQueue(label: "com.destinovacall.app.broadcast.link.video")
    private let context = CIContext(options: [.cacheIntermediates: false])
    private var listener: NWListener?
    private var client: NWConnection?
    private var ready = false
    private var cable = false
    private var sending = 0
    private var encoding = false
    private var encoder: LinkVideoEncoder?
    private var inFlight = 0
    private var failures = 0
    private var nextFrame = 0.0
    private var lastFrame = 0.0
    private var timer: DispatchSourceTimer?
    private var state = "waiting"
    private var error: String?
    private var stopped = false
    private var since = Date()
    private var samples: [Int16] = []

    var onEnd: ((String) -> Void)?

    /// The connection the app asked for in the last two minutes, if any (used once).
    static func armed(in container: URL) -> PhoneLink? {
        let file = container.appendingPathComponent("phone_link.json")
        guard let data = try? Data(contentsOf: file) else { return nil }
        try? FileManager.default.removeItem(at: file)
        guard let map = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let at = (map["armedAt"] as? NSNumber)?.doubleValue, abs(Date().timeIntervalSince1970 - at) < 120,
              let hex = map["key"] as? String, let key = PhoneLink.unhex(hex), key.count == 32 else { return nil }
        return PhoneLink(key: key, screen: map["screen"] as? Bool ?? true, sound: map["sound"] as? Bool ?? true,
                         statusFile: container.appendingPathComponent("phone_link_status.json"))
    }

    private init(key: Data, screen: Bool, sound: Bool, statusFile: URL) {
        self.key = key
        self.screen = screen
        self.sound = sound
        self.statusFile = statusFile
    }

    private static func unhex(_ text: String) -> Data? {
        var data = Data()
        var index = text.startIndex
        while index < text.endIndex {
            let next = text.index(index, offsetBy: 2, limitedBy: text.endIndex) ?? text.endIndex
            guard let byte = UInt8(text[index..<next], radix: 16) else { return nil }
            data.append(byte)
            index = next
        }
        return data
    }

    func start() {
        queue.async {
            do {
                let parameters = NWParameters.tcp
                parameters.allowLocalEndpointReuse = true
                if let tcp = parameters.defaultProtocolStack.transportProtocol as? NWProtocolTCP.Options {
                    tcp.noDelay = true
                }
                let listener = try NWListener(using: parameters, on: NWEndpoint.Port(rawValue: PhoneLink.port)!)
                listener.newConnectionHandler = { [weak self] connection in self?.accept(connection) }
                listener.stateUpdateHandler = { [weak self] state in
                    guard let self else { return }
                    if case .failed(let error) = state {
                        self.end("Couldn't wait for your PC: \(error.localizedDescription)")
                    }
                }
                listener.start(queue: self.queue)
                self.listener = listener
            } catch {
                self.end("Couldn't wait for your PC: \(error.localizedDescription)")
                return
            }
            let timer = DispatchSource.makeTimerSource(queue: self.queue)
            timer.schedule(deadline: .now(), repeating: .seconds(2))
            timer.setEventHandler { [weak self] in self?.tick() }
            timer.resume()
            self.timer = timer
        }
    }

    func stop() {
        queue.async {
            guard !self.stopped else { return }
            self.stopped = true
            self.state = "off"
            self.writeStatus()
            self.timer?.cancel()
            self.listener?.cancel()
            self.client?.cancel()
            self.client = nil
        }
    }

    private func end(_ message: String) {
        guard !stopped else { return }
        error = message
        stopped = true
        state = "off"
        writeStatus()
        timer?.cancel()
        listener?.cancel()
        client?.cancel()
        onEnd?(message)
    }

    // Nobody came for two minutes: the PC isn't reachable from here.
    private func tick() {
        if client == nil || !ready {
            if state == "waiting" && Date().timeIntervalSince(since) > 120 {
                end("Your PC didn't connect. Check it's on the same Wi-Fi, or plugged in with the Apple Devices app on it.")
                return
            }
        } else {
            send(4, Data())
        }
        writeStatus()
    }

    private func writeStatus() {
        var map: [String: Any] = ["state": state, "at": Date().timeIntervalSince1970]
        if ready { map["route"] = cable ? "cable" : "wifi" }
        if let error { map["error"] = error }
        if let data = try? JSONSerialization.data(withJSONObject: map) { try? data.write(to: statusFile, options: .atomic) }
    }

    private func accept(_ connection: NWConnection) {
        guard !stopped else { connection.cancel(); return }
        connection.start(queue: queue)
        // Exactly the hello, within a few seconds, or it's closed.
        connection.receive(minimumIncompleteLength: 37, maximumLength: 37) { [weak self] data, _, _, _ in
            guard let self, !self.stopped else { connection.cancel(); return }
            guard let data, data.count == 37, data.prefix(4) == Data("DLK1".utf8),
                  PhoneLink.same(data.suffix(32), self.key) else {
                connection.cancel()
                return
            }
            // A newer PC (or the same one again) takes over.
            self.client?.cancel()
            self.client = connection
            self.ready = true
            let flags = data[data.startIndex + 4]
            self.cable = (flags & 1) == 0
            self.encoder = self.screen && (flags & 2) != 0 ? LinkVideoEncoder() : nil
            self.inFlight = 0
            self.nextFrame = 0
            self.failures = 0
            self.sending = 0
            self.state = "connected"
            connection.stateUpdateHandler = { [weak self] state in
                guard let self, connection === self.client else { return }
                switch state {
                case .failed, .cancelled: self.lost(connection)
                default: break
                }
            }
            self.watchClose(connection)
            let info: [String: Any] = ["screen": self.screen, "sound": self.sound]
            if let json = try? JSONSerialization.data(withJSONObject: info) { self.send(3, json) }
            self.writeStatus()
        }
        queue.asyncAfter(deadline: .now() + 5) { [weak self] in
            if self?.client !== connection { connection.cancel() }
        }
    }

    // The PC sends nothing more; reading tells when it goes.
    private func watchClose(_ connection: NWConnection) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 1024) { [weak self] _, _, done, error in
            guard let self, connection === self.client else { return }
            if done || error != nil { self.lost(connection); return }
            self.watchClose(connection)
        }
    }

    private func lost(_ connection: NWConnection) {
        guard connection === client else { return }
        connection.cancel()
        client = nil
        encoder = nil
        ready = false
        state = "waiting"
        since = Date()
        writeStatus()
    }

    private static func same(_ a: Data, _ b: Data) -> Bool {
        guard a.count == b.count else { return false }
        var diff: UInt8 = 0
        for (x, y) in zip(a, b) { diff |= x ^ y }
        return diff == 0
    }

    /// One message to the PC (on [queue]). [counted]: a picture, so that no more are made while two are still on
    /// their way (a slow Wi-Fi then gets fewer pictures instead of later ones).
    private func send(_ type: UInt8, _ body: Data, counted: Bool = false) {
        guard let client, ready else { return }
        var message = Data(capacity: body.count + 5)
        message.append(type)
        var length = UInt32(body.count).bigEndian
        withUnsafeBytes(of: &length) { message.append(contentsOf: $0) }
        message.append(body)
        sendMessage(message, to: client, counted: counted)
    }

    private func sendMessage(_ message: Data, to client: NWConnection, counted: Bool) {
        if counted { sending += 1 }
        client.send(content: message, completion: .contentProcessed { [weak self] error in
            guard let self, self.client === client else { return }
            if counted { self.sending = max(0, self.sending - 1) }
            if error != nil { self.lost(client) }
        })
    }

    func append(_ sample: CMSampleBuffer, type: RPSampleBufferType) {
        switch type {
        case .video where screen: picture(sample)
        case .audioApp where sound: audio(sample)
        default: break
        }
    }

    private func picture(_ sample: CMSampleBuffer) {
        guard let buffer = CMSampleBufferGetImageBuffer(sample) else { return }
        let timestamp = CMSampleBufferGetPresentationTimeStamp(sample)
        let now = timestamp.seconds.isFinite ? timestamp.seconds : CACurrentMediaTime()
        let state: (client: NWConnection, cable: Bool, encoder: LinkVideoEncoder?)? = queue.sync {
            guard ready, let client else { return nil }
            if let encoder {
                // Use capture timestamps, not callback timing. Keep fractional cadence across jitter.
                guard sending + inFlight < 3 else { return nil }
                if abs(nextFrame - now) > 0.1 { nextFrame = now }
                guard now + 0.002 >= nextFrame else { return nil }
                nextFrame = max(nextFrame + 1.0 / 60, now + 1.0 / 120)
                inFlight += 1
                return (client, cable, encoder)
            }
            guard !encoding, sending < 2, now - lastFrame >= 1.0 / 31 else { return nil }
            encoding = true
            lastFrame = now
            return (client, cable, nil)
        }
        guard let state else { return }
        let raw = CMGetAttachment(sample, key: RPVideoSampleOrientationKey as CFString, attachmentModeOut: nil)?.uint32Value ?? 1
        let orientation = CGImagePropertyOrientation(rawValue: raw) ?? .up
        encodeQueue.async { [weak self] in
            guard let self else { return }
            if let codec = state.encoder {
                let frame = CIImage(cvPixelBuffer: buffer).oriented(orientation)
                let connection = state.client
                codec.encode(frame, time: timestamp, cable: state.cable) { [weak self] packet in
                    guard let self else { return }
                    self.queue.async {
                        guard self.client === connection else { return }
                        self.inFlight = max(0, self.inFlight - 1)
                        if let packet {
                            self.failures = 0
                            self.send(5, packet, counted: true)
                        } else {
                            self.failures += 1
                            if self.failures >= 5 { self.encoder = nil }
                        }
                    }
                }
                return
            }
            defer { self.queue.async { self.encoding = false } }
            var image = CIImage(cvPixelBuffer: buffer).oriented(orientation)
            // A cable takes full HD; Wi-Fi gets 1280 on the long side, to stay smooth on a busy network.
            let longest = max(image.extent.width, image.extent.height)
            let limit: CGFloat = state.cable ? 1920 : 1280
            if longest > limit {
                let scale = limit / longest
                image = image.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
            }
            image = image.transformed(by: CGAffineTransform(translationX: -image.extent.origin.x, y: -image.extent.origin.y))
            let quality = state.cable ? 0.8 : 0.6
            guard let jpeg = self.context.jpegRepresentation(
                of: image, colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!,
                options: [kCGImageDestinationLossyCompressionQuality as CIImageRepresentationOption: quality])
            else { return }
            self.queue.async { if self.client === state.client { self.send(1, jpeg, counted: true) } }
        }
    }

    private func audio(_ sample: CMSampleBuffer) {
        #if canImport(DestinovaBroadcastAudio)
        if withBroadcastPCM(sample, { pcm, rate in
            let size = 10 + pcm.frames * (pcm.right == nil ? 2 : 4)
            guard size <= 16 * 1024 * 1024 + 5, rate <= Double(UInt32.max) else { return }
            var packet = Data(count: size)
            let written = packet.withUnsafeMutableBytes { (bytes: UnsafeMutableRawBufferPointer) in
                broadcast_link(&pcm, UInt32(rate), bytes.baseAddress!.assumingMemoryBound(to: UInt8.self), size)
            }
            guard written == size else { return }
            queue.async { [packet] in
                guard let client = self.client, self.ready else { return }
                self.sendMessage(packet, to: client, counted: false)
            }
        }) { return }
        #endif
        guard let description = CMSampleBufferGetFormatDescription(sample),
              let format = CMAudioFormatDescriptionGetStreamBasicDescription(description)?.pointee,
              format.mFormatID == kAudioFormatLinearPCM, format.mSampleRate > 0 else { return }
        let frames = CMSampleBufferGetNumSamples(sample)
        guard frames > 0 else { return }
        let isFloat = format.mFormatFlags & kAudioFormatFlagIsFloat != 0
        let bigEndian = format.mFormatFlags & kAudioFormatFlagIsBigEndian != 0
        let separate = format.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0
        let channels = max(1, Int(format.mChannelsPerFrame))
        let bits = Int(format.mBitsPerChannel)
        guard (isFloat && bits == 32) || (!isFloat && bits == 16) else { return }
        let out = min(channels, 2)
        samples.removeAll(keepingCapacity: true)
        samples.reserveCapacity(frames * out)
        do {
            try sample.withAudioBufferList { list, _ in
                func value(_ buffer: AudioBuffer, _ index: Int) -> Int16 {
                    guard let data = buffer.mData else { return 0 }
                    if isFloat {
                        var raw = data.load(fromByteOffset: index * 4, as: UInt32.self)
                        if bigEndian { raw = raw.byteSwapped }
                        return Int16(max(-32768, min(32767, Float(bitPattern: raw) * 32767)))
                    }
                    var raw = data.load(fromByteOffset: index * 2, as: UInt16.self)
                    if bigEndian { raw = raw.byteSwapped }
                    return Int16(bitPattern: raw)
                }
                for i in 0..<frames {
                    for c in 0..<out {
                        if separate {
                            samples.append(c < list.count ? value(list[c], i) : 0)
                        } else if let first = list.first {
                            samples.append(value(first, i * channels + c))
                        }
                    }
                }
            }
        } catch {
            return
        }
        var body = Data(capacity: 5 + samples.count * 2)
        var rate = UInt32(format.mSampleRate).bigEndian
        withUnsafeBytes(of: &rate) { body.append(contentsOf: $0) }
        body.append(UInt8(out))
        // Little-endian, as the phone keeps them.
        samples.withUnsafeBufferPointer { body.append($0) }
        queue.async { self.send(2, body) }
    }
}

#if canImport(HaishinKit)
// Keep the ReplayKit clock shared with audio. Smooth small capture jitter, but never
// fill a stall with repeated frames or let the video clock drift away from the source.
struct BroadcastCadence {
    private var input: Double?
    private var output: Double?
    private var worstGap = 0.0
    private var gaps = 0, invalid = 0, skipped = 0
    var drawFailures = 0
    var hasIssue: Bool { drawFailures > 0 || worstGap >= 0.075 || invalid > 0 || gaps >= 5 }

    mutating func accept(_ time: Double, fps: Int) -> Double? {
        guard fps > 0, time.isFinite, time >= 0 else { invalid += 1; return nil }
        let period = 1.0 / Double(fps)
        if let previous = input {
            guard time > previous else { invalid += 1; return nil }
            let delta = time - previous
            worstGap = max(worstGap, delta)
            if delta > 1.5 * period { gaps += 1 }
        }
        input = time
        if let previous = output {
            let ideal = previous + period
            if time < ideal - period * 0.45 { skipped += 1; return nil }
            if abs(time - ideal) <= period * 0.45 {
                // Follow clock skew slowly (e.g. 59.94 Hz), without copying every wobble.
                output = ideal + (time - ideal) * 0.1
                return output
            }
        }
        output = time
        return time
    }

    mutating func report() -> String {
        defer { worstGap = 0; gaps = 0; invalid = 0; skipped = 0; drawFailures = 0 }
        return String(format: "input gaps %d, max %.1f ms, invalid/repeated timestamps %d, rate skips %d, draw failures %d",
                      gaps, worstGap * 1000, invalid, skipped, drawFailures)
    }
}

// Allow short bursts. Reconnect only when several seconds of encoded media are
// still queued on the next reading, and the backlog is not draining.
struct BroadcastBacklog {
    private var previous: Int64 = 0
    private var congested = false
    private(set) var recovered = false

    mutating func stalled(bytes: Int64, bitrate: Int) -> Bool {
        defer { previous = bytes }
        let threshold = Int64(max(bitrate, 1)) / 4
        recovered = congested && bytes < threshold / 8
        if recovered { congested = false }
        if bytes >= threshold { congested = true }
        return previous >= threshold && bytes >= previous
    }
}

// Approximate screen motion from a sparse grid. No pixels leave the process and
// static screens are never discarded (the camera or alerts may still be moving).
struct ScreenMotion {
    private var last = [Int](repeating: 0, count: 16 * 9)
    private var initialized = false
    private var samples = 0, unchanged = 0, motion = 0
    private var score = 0.0
    private(set) var moving = false
    private var fastFrames = 0

    mutating func sample(_ luma: (Int, Int) -> Int) {
        var changed = 0, difference = 0
        for i in last.indices {
            let value = luma(i % 16, i / 16)
            let delta = abs(last[i] - value)
            difference += delta
            if delta > 2 { changed += 1 }
            last[i] = value
        }
        if initialized {
            samples += 1
            if changed == 0 { unchanged += 1 }
            motion += difference
            // A single scene cut should not soften the next still frame. Use hysteresis
            // so that short pauses in a pan do not alternate between sharp and soft.
            score = 0.82 * score + 0.18 * min(24, Double(difference) / Double(last.count))
            if score >= 7 { moving = true }
            if score < 3 { moving = false }
            if moving { fastFrames += 1 }
        }
        initialized = true
    }

    mutating func report() -> String {
        defer { samples = 0; unchanged = 0; motion = 0; fastFrames = 0 }
        guard samples > 0 else { return "screen motion unavailable" }
        return String(format: "similar screen samples %d/%d, mean luma change %.1f/255",
                      unchanged, samples, Double(motion) / Double(samples * last.count))
            + ", fast motion frames " + String(fastFrames)
    }
}

// Keep recent readings and thin older ones in pairs, preferring incidents.
func compactBroadcast(_ lines: [String]) -> [String] {
    guard lines.count >= 4 else { return lines }
    var kept = [lines[0], lines[1]]
    let end = lines.count / 2
    var i = 2
    while i + 1 < end {
        kept.append(lines[i + 1].contains(" | incident") ? lines[i + 1] : lines[i])
        i += 2
    }
    kept.append(contentsOf: lines[i...])
    return kept
}

// Diagnostic video only. Use the same compressed access units and timestamps as
// the RTMP muxer. Never wait for disk I/O on the transport or ReplayKit threads.
private final class ComparisonClip {
    private let queue = DispatchQueue(label: "com.destinovacall.app.broadcast.clip", qos: .utility)
    private let slots = DispatchSemaphore(value: 12)
    private let done = DispatchGroup()
    private let folder: URL
    private let partial: URL
    private let final: URL
    private var writer: AVAssetWriter?
    private var input: AVAssetWriterInput?
    private var start: Double?
    private var finishing = false
    private var remaining = 0
    private let lock = NSLock()
    private var message = "Waiting for video"
    var status: String {
        lock.lock()
        defer { lock.unlock() }
        return message
    }

    init(container: URL) {
        let directory = container.appendingPathComponent("ComparisonClips", isDirectory: true)
        folder = directory
        partial = directory.appendingPathComponent("current.partial")
        final = directory.appendingPathComponent("Destinova-\(Int(Date().timeIntervalSince1970)).mov")
    }

    private func note(_ text: String) {
        lock.lock()
        message = text
        lock.unlock()
    }

    func begin() {
        done.enter()
    }

    func enqueue(_ sample: CMSampleBuffer, keyframe: Bool) {
        lock.lock()
        let enabled = accepting
        lock.unlock()
        guard enabled else { return }
        guard slots.wait(timeout: .now()) == .success else {
            queue.async { self.finish("Storage was too slow") }
            return
        }
        queue.async {
            defer { self.slots.signal() }
            self.append(sample, keyframe: keyframe)
        }
    }

    private var accepting = true

    private func append(_ sample: CMSampleBuffer, keyframe: Bool) {
        guard !finishing else { return }
        let pts = CMSampleBufferGetPresentationTimeStamp(sample)
        guard pts.seconds.isFinite else { return }
        if writer == nil {
            guard keyframe, let format = CMSampleBufferGetFormatDescription(sample) else { return }
            do {
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                try? FileManager.default.removeItem(at: partial)
                let output = try AVAssetWriter(outputURL: partial, fileType: .mov)
                let track = AVAssetWriterInput(mediaType: .video, outputSettings: nil, sourceFormatHint: format)
                track.expectsMediaDataInRealTime = true
                guard output.canAdd(track) else { return finish("Unsupported video format") }
                output.add(track)
                output.movieFragmentInterval = CMTime(seconds: 2, preferredTimescale: 600)
                guard output.startWriting() else { return finish("Could not start writing") }
                output.startSession(atSourceTime: pts)
                writer = output
                input = track
                start = pts.seconds
                note("Recording the comparison clip")
            } catch { return finish("Could not create the clip") }
        }
        guard let input, let start else { return }
        if pts.seconds - start >= 180 { return finish() }
        if remaining <= 0 {
            let free = try? folder.resourceValues(forKeys: [.volumeAvailableCapacityKey]).volumeAvailableCapacity
            if let free, free < 150_000_000 { return finish("Low storage") }
            remaining = 120
        }
        remaining -= 1
        guard input.isReadyForMoreMediaData, input.append(sample) else { return finish("Storage was too slow") }
    }

    private func finish(_ reason: String? = nil) {
        guard !finishing else { return }
        finishing = true
        lock.lock()
        accepting = false
        lock.unlock()
        guard let writer, writer.status == .writing else {
            try? FileManager.default.removeItem(at: partial)
            note(reason ?? "No comparison clip was saved")
            done.leave()
            return
        }
        input?.markAsFinished()
        writer.finishWriting {
            defer { self.done.leave() }
            if writer.status == .completed,
               (try? FileManager.default.moveItem(at: self.partial, to: self.final)) != nil {
                self.note(reason.map { "Short clip saved (\($0))" } ?? "Comparison clip saved")
            } else {
                try? FileManager.default.removeItem(at: self.partial)
                self.note("Could not save the comparison clip")
            }
        }
    }

    func stop() {
        queue.async { self.finish() }
        // iOS may terminate the extension immediately after broadcastFinished returns.
        if done.wait(timeout: .now() + 1.5) == .timedOut { note("Finishing the comparison clip") }
    }
}

// Use the same dimensions and timing for rendering, compression and RTMP metadata.
struct VerticalProfile {
    let hd: Bool
    var width: Int { hd ? 1080 : 720 }
    var height: Int { hd ? 1920 : 1280 }
    var fps: Int { hd ? 60 : 30 }
    var bitrate: Int { hd ? 12_000_000 : 6_000_000 }
}

// A live-only portrait scene has no consumer until YouTube accepts publishing.
// Replay owns the same encoder and must keep receiving every frame offline.
final class VerticalDemand {
    private let lock = NSLock()
    private var publishing = false
    private var needsSync = false

    func setPublishing(_ active: Bool) {
        lock.lock()
        publishing = active
        needsSync = active
        lock.unlock()
    }

    func shouldRender(replay: Bool) -> Bool {
        if replay { return true }
        lock.lock()
        defer { lock.unlock() }
        return publishing
    }

    // Consume only after drawing succeeds, including after a pool miss.
    func takeSyncRequest() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        let needed = needsSync
        needsSync = false
        return needed
    }
}

func verticalRetryDeadline(attempt: Int, now: DispatchTime = .now()) -> DispatchTime {
    now + .seconds(min(8, 1 << attempt))
}

// The second YouTube ingest has its own connection and audio muxer. A lost
// vertical connection must never stop wide capture or either replay writer.
private final class VerticalLive: NSObject {
    private let connection = RTMPConnection()
    private lazy var stream = RTMPStream(connection: connection)
    private let queue = DispatchQueue(label: "com.destinovacall.vertical.live")
    private let url: String
    private let key: String
    private let bitrate: Int
    private var message = "Connecting vertical stream…"
    let demand = VerticalDemand()
    private var publishing = false {
        didSet { demand.setPublishing(publishing) }
    }
    private var awaitingKeyframe = true
    private var stopped = false
    private var retrying = false
    private var retries = 0

    init(url: String, key: String, width: Int, height: Int, fps: Int, bitrate: Int) {
        self.url = url
        self.key = key
        self.bitrate = bitrate
        super.init()
        stream.externalVideo = true
        stream.videoSettings = VideoCodecSettings(videoSize: CGSize(width: width, height: height),
            bitRate: bitrate, profileLevel: kVTProfileLevel_H264_High_AutoLevel as String)
        stream.frameRate = Double(fps)
        var audio = stream.audioSettings
        audio.bitRate = 128_000
        stream.audioSettings = audio
    }

    func start() {
        connection.addEventListener(.rtmpStatus, selector: #selector(status(_:)), observer: self)
        connection.addEventListener(.ioError, selector: #selector(error(_:)), observer: self)
        connection.connect(url)
    }

    @objc private func status(_ notification: Notification) {
        guard let data = Event.from(notification).data as? ASObject, let code = data["code"] as? String else { return }
        queue.async {
            guard !self.stopped, !self.retrying else { return }
            switch code {
            case RTMPConnection.Code.connectSuccess.rawValue:
                self.stream.publish(self.key)
            case RTMPStream.Code.publishStart.rawValue:
                self.awaitingKeyframe = true
                self.publishing = true
                self.message = "Vertical stream connected to YouTube"
            case RTMPStream.Code.publishBadName.rawValue, RTMPConnection.Code.connectRejected.rawValue:
                self.finish("YouTube rejected the vertical stream. Check the second key.")
            case RTMPConnection.Code.connectClosed.rawValue, RTMPConnection.Code.connectFailed.rawValue,
                 RTMPConnection.Code.connectInvalidApp.rawValue, RTMPStream.Code.connectClosed.rawValue,
                 RTMPStream.Code.connectFailed.rawValue, RTMPStream.Code.connectRejected.rawValue:
                self.lost()
            default: break
            }
        }
    }

    @objc private func error(_ notification: Notification) {
        queue.async { self.lost() }
    }

    private func lost() {
        guard !stopped, !retrying else { return }
        publishing = false
        guard retries < 5 else { finish("Vertical stream disconnected. Wide stream continues."); return }
        retries += 1
        retrying = true
        message = "Reconnecting vertical stream…"
        stream.close()
        connection.close()
        queue.asyncAfter(deadline: verticalRetryDeadline(attempt: retries)) { [weak self] in
            guard let self, !self.stopped else { return }
            self.retrying = false
            self.connection.connect(self.url)
        }
    }

    func append(_ sample: CMSampleBuffer, video: Bool, keyframe: Bool = false) {
        queue.async {
            guard self.publishing else { return }
            // RTMP starts each track at zero. Don't start audio while waiting for an IDR.
            if self.awaitingKeyframe {
                guard video && keyframe else { return }
                self.awaitingKeyframe = false
            }
            if self.connection.broadcastQueueBytes > Int64(self.bitrate) / 4 {
                self.lost()
                return
            }
            if video { self.stream.appendEncodedVideo(sample) }
            else { self.stream.append(sample) }
        }
    }

    func report() -> String { queue.sync { message } }

    func stop(_ reason: String) {
        queue.sync { finish(reason) }
    }

    private func finish(_ reason: String) {
        guard !stopped else { return }
        stopped = true
        publishing = false
        message = reason
        connection.removeEventListener(.rtmpStatus, selector: #selector(status(_:)), observer: self)
        connection.removeEventListener(.ioError, selector: #selector(error(_:)), observer: self)
        stream.close()
        connection.close()
    }
}

// The compression callback can outlive the last submitted frame.
private final class VerticalOutput {
    let buffer: ReplayBuffer?
    let live: VerticalLive?

    private let statsLock = NSLock()
    private var encoded = 0
    private var dropped = 0

    func count(encoded success: Bool) {
        statsLock.lock()
        if success { encoded += 1 } else { dropped += 1 }
        statsLock.unlock()
    }

    func takeCounts() -> (frames: Int, dropped: Int) {
        statsLock.lock()
        defer { statsLock.unlock() }
        let result = (encoded, dropped)
        encoded = 0
        dropped = 0
        return result
    }

    init(buffer: ReplayBuffer?, live: VerticalLive?) {
        self.buffer = buffer
        self.live = live
    }

    func failed() {
        buffer?.encoderFailed()
        live?.stop("Vertical encoder unavailable. Try 720p30.")
    }
}

// A second scene needs its own encoder. Only compressed frames enter the replay
// ring. Keep at most three portrait pixel buffers in flight and never queue raw
// screen samples behind the live broadcast.
private final class VerticalReplay {
    let picture: StreamPicture
    let output: VerticalOutput
    private let profile: VerticalProfile
    private let lock = NSLock()
    private var session: VTCompressionSession?

    init(picture: StreamPicture, buffer: ReplayBuffer?, url: String, key: String?, profile: VerticalProfile) {
        self.profile = profile
        self.picture = picture
        let live: VerticalLive?
        if let key {
            live = VerticalLive(url: url, key: key, width: profile.width, height: profile.height,
                                fps: profile.fps, bitrate: profile.bitrate)
        } else { live = nil }
        output = VerticalOutput(buffer: buffer, live: live)
    }

    func start() {
        var encoder: VTCompressionSession?
        let status = VTCompressionSessionCreate(
            allocator: kCFAllocatorDefault, width: Int32(profile.width), height: Int32(profile.height), codecType: kCMVideoCodecType_H264,
            encoderSpecification: nil, imageBufferAttributes: nil, compressedDataAllocator: nil,
            outputCallback: { context, _, status, _, sample in
                guard let context else { return }
                let output = Unmanaged<VerticalOutput>.fromOpaque(context).takeUnretainedValue()
                guard status == noErr else { output.failed(); return }
                guard let sample, CMSampleBufferDataIsReady(sample) else { output.count(encoded: false); return }
                output.count(encoded: true)
                let attachments = sample.sampleAttachments
                let key = attachments.isEmpty || attachments[0][.notSync] == nil
                output.buffer?.append(sample, video: true, key: key)
                output.live?.append(sample, video: true, keyframe: key)
            }, refcon: Unmanaged.passUnretained(output).toOpaque(), compressionSessionOut: &encoder)
        guard status == noErr, let encoder else { output.failed(); return }
        let options: [String: Any] = [
            kVTCompressionPropertyKey_RealTime as String: true,
            kVTCompressionPropertyKey_AllowFrameReordering as String: false,
            kVTCompressionPropertyKey_AverageBitRate as String: profile.bitrate,
            kVTCompressionPropertyKey_ExpectedFrameRate as String: profile.fps,
            kVTCompressionPropertyKey_MaxKeyFrameInterval as String: profile.fps * 2,
            kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration as String: 2
        ]
        guard VTSessionSetProperties(encoder, propertyDictionary: options as CFDictionary) == noErr,
              VTCompressionSessionPrepareToEncodeFrames(encoder) == noErr else {
            VTCompressionSessionInvalidate(encoder)
            output.failed()
            return
        }
        session = encoder
        output.live?.start()
    }

    func append(_ sample: inout ScreenFrame) {
        guard lock.try() else { return }
        defer { lock.unlock() }
        guard let session else { return }
        let render = output.live?.demand.shouldRender(replay: output.buffer != nil) ?? (output.buffer != nil)
        guard let frame = picture.draw(&sample, fps: profile.fps, render: render) else { return }
        // Keep the replay's existing keyframe cadence when the stream shares it.
        let sync = output.buffer?.takeKeyframeRequest() ?? output.live?.demand.takeSyncRequest() ?? false
        let properties = sync
            ? [kVTEncodeFrameOptionKey_ForceKeyFrame as String: true] as CFDictionary : nil
        let status = VTCompressionSessionEncodeFrame(session, imageBuffer: frame.pixels,
            presentationTimeStamp: frame.timestamp, duration: frame.duration, frameProperties: properties, sourceFrameRefcon: nil, infoFlagsOut: nil)
        if status != noErr {
            VTCompressionSessionInvalidate(session)
            self.session = nil
            output.failed()
        }
    }

    func stop() {
        lock.lock()
        defer { lock.unlock() }
        if let session {
            VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: .invalid)
            VTCompressionSessionInvalidate(session)
            self.session = nil
        }
        output.live?.stop("Vertical stream stopped")
    }

    deinit {
        if let session { VTCompressionSessionInvalidate(session) }
    }
}

/// Streaming the screen to Twitch, YouTube or another RTMP server, straight from this extension with HaishinKit
/// (lib/stream_out.dart). The app "arms" it just before it opens the Start Broadcast sheet: it writes where to stream
/// to into `stream_out.json` in the shared app group; a broadcast started within two minutes of that is a stream,
/// any other is a screen shared in a call. What the stream is doing goes back in `stream_out_status.json`, which the
/// app reads.
///
/// Picture: the screen, turned the way the phone is held, fitted to the scene with the overlay on top (StreamPicture
/// below). Sound: what the phone plays, with your voice mixed in (StreamVoice below).
final class StreamOut: NSObject {
    private let url: String
    private let name: String
    private let place: String
    private let width: Int
    private let height: Int
    private let fps: Int
    private let hevc: Bool
    private let voiceClean: Bool
    private let bitrate: Int
    private let statusFile: URL
    private let sceneFile: URL
    private var sceneChanged: Date?
    private var sceneTimer: DispatchSourceTimer?
    private let levelsFile: URL
    private let statsFile: URL
    private let statsClock: DateFormatter = {
        let clock = DateFormatter()
        clock.dateFormat = "HH:mm:ss"
        return clock
    }()
    private var statsLines = 0
    private var statsTime = CACurrentMediaTime()
    private var uploaded: Int64 = 0
    private var backlog = BroadcastBacklog()
    private var healthySince: Double?
    private var levelsChanged: Date?
    private let voice: StreamVoice
    private let picture: StreamPicture
    private var cameras: [StreamCamera]
    private let pressure = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .global())
    deinit { pressure.cancel() }
    private let clip: ComparisonClip?
    private let replay: ReplayBuffer?

    func checkReplayRequest() { replay?.checkRequest() }
    private let vertical: VerticalReplay?
    private let local: Bool

    private let connection = RTMPConnection()
    private lazy var stream = RTMPStream(connection: connection)
    private let queue = DispatchQueue(label: "com.destinovacall.app.broadcast.stream")
    private var timer: DispatchSourceTimer?
    private var state = "connecting"
    private var everLive = false
    private var stopped = false
    private var retries = 0
    private var waitingToRetry = false

    /// The stream ended by itself: what to tell the person (iOS shows it).
    var onEnd: ((String) -> Void)?

    /// The stream the app asked for in the last two minutes, if any (used once).
    static func armed(in container: URL) -> StreamOut? {
        let file = container.appendingPathComponent("stream_out.json")
        guard let data = try? Data(contentsOf: file) else { return nil }
        try? FileManager.default.removeItem(at: file)
        guard let map = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let at = (map["armedAt"] as? NSNumber)?.doubleValue,
              abs(Date().timeIntervalSince1970 - at) < 120 else { return nil }
        let local = map["localOnly"] as? Bool == true
        let url = local ? "" : (map["url"] as? String ?? "")
        let name = local ? "" : (map["name"] as? String ?? "")
        let replay = ReplayBuffer(container: container, config: map)
        guard local ? replay != nil : (!url.isEmpty && !name.isEmpty) else { return nil }
        func number(_ key: String, _ fallback: Int) -> Int { (map[key] as? NSNumber)?.intValue ?? fallback }
        let width = number("width", 1280), height = number("height", 720)
        // The pictures the app drew (the layout; "Powered by Destinova"), and where they go: [x, y, width, height] from
        // the top left.
        func layer(_ name: String) -> (URL, CGRect)? {
            guard let file = map[name] as? String, let rect = map["\(name)Rect"] as? [NSNumber], rect.count == 4 else { return nil }
            return (container.appendingPathComponent(file),
                    CGRect(x: rect[0].doubleValue, y: rect[1].doubleValue, width: rect[2].doubleValue, height: rect[3].doubleValue))
        }
        var cameras = CameraInset.Registry()
        return StreamOut(
            url: url, name: name, place: map["where"] as? String ?? "the stream",
            width: width, height: height, fps: number("fps", 30) == 60 ? 60 : 30,
            bitrate: number("bitrate", 3_500_000), mic: (map["mic"] as? NSNumber)?.boolValue ?? true,
            clean: (map["clean"] as? NSNumber)?.boolValue ?? true,
            hevc: (map["hevc"] as? NSNumber)?.boolValue ?? false,
            picture: StreamPicture(width: width, height: height,
                                   motionFilter: map["motionFilter"] as? Bool == true,
                                   fit: map["fit"] as? String ?? "stretch",
                                   overlay: layer("overlay"), badge: layer("badge"),
                                   alerts: (map["alerts"] as? [String: Any]).flatMap {
                                       StreamAlerts(config: $0, container: container, width: width, height: height)
                                   },
                                   cameras: (map["cameras"] as? [[String: Any]] ?? []).compactMap {
                                       CameraInset(config: $0, canvas: CGSize(width: width, height: height), registry: &cameras)
                                   }, screen: StreamPicture.rect(map["screenRect"]), bufferLimit: map["limitCaptureBuffers"] as? Bool == true ? 4 : 8),
            vertical: {
                let key = !local && url == "rtmps://a.rtmps.youtube.com:443/live2" ? map["verticalKey"] as? String : nil
                guard replay?.portrait != nil || key != nil else { return nil }
                let profile = VerticalProfile(hd: map["vertical1080"] as? Bool == true)
                let scene = StreamPicture(width: profile.width, height: profile.height, motionFilter: false,
                    fit: map["verticalFit"] as? String ?? "bars",
                    overlay: layer("verticalOverlay"), badge: layer("verticalBadge"), alerts: nil,
                    cameras: (map["verticalCameras"] as? [[String: Any]] ?? []).compactMap {
                        CameraInset(config: $0, canvas: CGSize(width: profile.width, height: profile.height), registry: &cameras)
                    }, screen: StreamPicture.rect(map["verticalScreenRect"]), bufferLimit: 3)
                return VerticalReplay(picture: scene, buffer: replay?.portrait, url: url, key: key, profile: profile)
            }(),
            replay: replay, local: local, recordClip: map["recordClip"] as? Bool == true, container: container)
    }

    private init(url: String, name: String, place: String, width: Int, height: Int, fps: Int, bitrate: Int, mic: Bool, clean: Bool, hevc: Bool,
                 picture: StreamPicture, vertical: VerticalReplay?, replay: ReplayBuffer?, local: Bool, recordClip: Bool, container: URL) {
        self.replay = replay
        self.vertical = vertical
        var seen = Set<ObjectIdentifier>()
        let insets = picture.cameras + (vertical?.picture.cameras ?? [])
        cameras = insets.map(\.source).filter { seen.insert(ObjectIdentifier($0)).inserted }
        self.local = local
        clip = recordClip ? ComparisonClip(container: container) : nil
        self.picture = picture
        self.url = url
        self.name = name
        self.place = place
        self.width = width
        self.height = height
        self.fps = fps
        self.hevc = hevc
        voiceClean = clean && mic
        self.bitrate = bitrate
        statusFile = container.appendingPathComponent("stream_out_status.json")
        sceneFile = container.appendingPathComponent("stream_scene.plist")
        levelsFile = container.appendingPathComponent("stream_levels.json")
        statsFile = container.appendingPathComponent("stream_stats.txt")
        voice = StreamVoice(path: container.appendingPathComponent("stream_voice").path, wanted: mic, clean: clean)
        super.init()
        picture.onTrim = { [weak self] in
            self?.vertical?.picture.flushPool()
            self?.picture.clearCameraLayers()
            self?.vertical?.picture.clearCameraLayers()
        }
        pressure.setEventHandler { [weak self] in
            self?.picture.requestTrim()
        }
        pressure.resume()
    }

    /// Whether this device has a hardware HEVC encoder for that size.
    static func encodesHEVC(width: Int, height: Int) -> Bool {
        // Asking for the hardware encoder by name needs iOS 17.4; older ones stay on H.264.
        guard #available(iOS 17.4, *) else { return false }
        var session: VTCompressionSession?
        let spec = [kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder as String: true] as CFDictionary
        let made = VTCompressionSessionCreate(
            allocator: kCFAllocatorDefault, width: Int32(width), height: Int32(height), codecType: kCMVideoCodecType_HEVC,
            encoderSpecification: spec, imageBufferAttributes: nil, compressedDataAllocator: nil, outputCallback: nil,
            refcon: nil, compressionSessionOut: &session)
        if let session = session { VTCompressionSessionInvalidate(session) }
        return made == noErr && session != nil
    }

    func start() {
        // HEVC (sharper for the same bitrate) when the app asked for it (YouTube takes it, over enhanced RTMP; Twitch
        // doesn't) and this device encodes it in hardware; else H.264 High (sharper than Main; every phone can).
        let hevc = self.hevc && StreamOut.encodesHEVC(width: width, height: height)
        var video = VideoCodecSettings(
            videoSize: CGSize(width: width, height: height),
            bitRate: bitrate,
            profileLevel: hevc ? kVTProfileLevel_HEVC_Main_AutoLevel as String : kVTProfileLevel_H264_High_AutoLevel as String,
            scalingMode: .letterbox,
            bitRateMode: .average,
            maxKeyFrameIntervalDuration: 2)
        // Gate frames before drawing. HaishinKit's interval filter compares against the
        // last asynchronous encoder callback and can discard evenly spaced input.
        video.broadcastFPS = fps
        // A constant bitrate (iOS 16 and newer), as OBS sends: with an average one the encoder sent far less than asked
        // (2 Mbit/s for 1080p) on calm pictures, so YouTube warned and every movement turned blocky.
        if #available(iOS 16.0, *) { video.bitRateMode = .constant }
        stream.videoSettings = video
        // Told to YouTube/Twitch when the stream starts (HaishinKit says 30 unless set): with 30 there, YouTube
        // showed a 30 fps stream until it had counted the frames itself.
        stream.frameRate = Double(fps)
        var audio = stream.audioSettings
        audio.bitRate = 128_000
        stream.audioSettings = audio
        // The bitrate stays as chosen, as in OBS: lowering it whenever the connection hiccuped made the picture blocky.
        connection.addEventListener(.rtmpStatus, selector: #selector(onStatus(_:)), observer: self)
        connection.addEventListener(.ioError, selector: #selector(onError(_:)), observer: self)
        clip?.begin()
        replay?.begin()
        vertical?.start()
        if replay != nil || clip != nil {
            BroadcastMeter.shared.setVideoTap { [weak self] sample, keyframe in
                self?.replay?.append(sample, video: true, key: keyframe)
                self?.clip?.enqueue(sample, keyframe: keyframe)
            }
        }
        picture.prepareBadge(fallback: vertical?.picture)
        picture.alerts?.start()
        cameras.forEach { $0.start() }
        let header = "\(width)x\(height) at \(fps) fps, \(hevc ? "HEVC" : "H.264 High"), \(bitrate / 1_000_000) Mbit/s, "
            + "\(StreamPicture.sharpScaling ? "sharp" : "plain") scaling, motion filter \(picture.motionFilter ? "on" : "off"), Rec. 709 video range, microphone noise removal \(voiceClean ? "on" : "off"), "
            + "\(ProcessInfo.processInfo.processorCount) cores, \(ProcessInfo.processInfo.physicalMemory >> 30) GB"
        queue.async {
            self.writeStats(header: header)
            self.readLevels()
            if self.local {
                self.stream.startLocalCapture()
                self.state = "local"
            } else {
                self.connection.connect(self.url)
            }
            self.write()
        }
        // The app takes a status older than a few seconds as "the stream is gone" (iOS can close this extension).
        let timer = DispatchSource.makeTimerSource(queue: queue)
        timer.schedule(deadline: .now() + 2, repeating: 2)
        timer.setEventHandler { [weak self] in
            self?.readLevels()
            self?.write()
            self?.writeStats()
        }
        timer.resume()
        self.timer = timer
        let scenes = DispatchSource.makeTimerSource(queue: queue)
        scenes.schedule(deadline: .now(), repeating: .milliseconds(300))
        scenes.setEventHandler { [weak self] in self?.readScene() }
        scenes.resume()
        sceneTimer = scenes
    }

    private func readScene() {
        guard !stopped,
              let changed = (try? FileManager.default.attributesOfItem(atPath: sceneFile.path))?[.modificationDate] as? Date,
              changed != sceneChanged,
              let data = try? Data(contentsOf: sceneFile),
              let map = (try? PropertyListSerialization.propertyList(from: data, options: [], format: nil)) as? [String: Any]
        else { return }
        sceneChanged = changed
        let before = cameras
        var registry = CameraInset.Registry()
        for inset in picture.cameras + (vertical?.picture.cameras ?? []) {
            registry.sources[inset.id] = inset.source
        }
        picture.applyScene(map, registry: &registry)
        var seen = Set<ObjectIdentifier>()
        cameras = (picture.cameras + (vertical?.picture.cameras ?? [])).map(\.source).filter { seen.insert(ObjectIdentifier($0)).inserted }
        for source in before where !seen.contains(ObjectIdentifier(source)) { source.stop() }
        for source in cameras where !before.contains(where: { $0 === source }) { source.start() }
    }

    /// Stopped by the person (the app's button, or iOS's own).
    func stop() {
        queue.sync {
            guard !stopped else { return }
            stopped = true
            state = "off"
            BroadcastMeter.shared.setVideoTap(nil)
            vertical?.stop()
            replay?.stop()
            clip?.stop()
            write()
            close()
        }
    }

    func append(_ sampleBuffer: CMSampleBuffer, type: RPSampleBufferType) {
        guard CMSampleBufferDataIsReady(sampleBuffer) else { return }
        switch type {
        case .video:
            var frame = ScreenFrame(sampleBuffer)
            if let drawn = picture.drawSample(&frame, fps: fps) { stream.append(drawn) }
            vertical?.append(&frame)
        case .audioApp:
            let mixed = voice.mixed(into: sampleBuffer, alert: picture.alerts?.sound) ?? sampleBuffer
            replay?.append(mixed, video: false)
            vertical?.output.live?.append(mixed, video: false)
            if !local { stream.append(mixed) }
        case .audioMic:
            voice.microphone(sampleBuffer)
        @unknown default:
            break
        }
    }

    private func close() {
        sceneTimer?.cancel()
        sceneTimer = nil
        try? FileManager.default.removeItem(at: sceneFile)
        picture.alerts?.stop()
        cameras.forEach { $0.stop() }
        timer?.cancel()
        timer = nil
        connection.removeEventListener(.rtmpStatus, selector: #selector(onStatus(_:)), observer: self)
        connection.removeEventListener(.ioError, selector: #selector(onError(_:)), observer: self)
        if local { stream.stopLocalCapture() }
        else { stream.close(); connection.close() }
    }

    @objc private func onStatus(_ notification: Notification) {
        let event = Event.from(notification)
        guard let data = event.data as? ASObject, let code = data["code"] as? String else { return }
        queue.async { self.handle(code) }
    }

    @objc private func onError(_ notification: Notification) {
        queue.async { self.lost() }
    }

    private func handle(_ code: String) {
        guard !stopped else { return }
        switch code {
        case RTMPConnection.Code.connectSuccess.rawValue:
            stream.publish(name)
        case RTMPStream.Code.publishStart.rawValue:
            everLive = true
            healthySince = CACurrentMediaTime()
            uploaded = 0
            backlog = BroadcastBacklog()
            state = "live"
            write()
        case RTMPConnection.Code.connectClosed.rawValue, RTMPConnection.Code.connectFailed.rawValue,
             RTMPConnection.Code.connectRejected.rawValue, RTMPConnection.Code.connectInvalidApp.rawValue,
             RTMPStream.Code.publishBadName.rawValue, RTMPStream.Code.connectClosed.rawValue,
             RTMPStream.Code.connectFailed.rawValue, RTMPStream.Code.connectRejected.rawValue:
            lost()
        default:
            break
        }
    }

    /// The connection dropped: tries again a few times once it has been live; a stream that never got through (a
    /// wrong key or address) ends at once.
    private func lost() {
        guard !local, !stopped, !waitingToRetry else { return }
        if !everLive || retries >= 8 {
            let message = everLive
                ? "The connection to \(place) was lost."
                : "\(place) didn't accept the stream. Check the stream key."
            stopped = true
            state = "off"
            BroadcastMeter.shared.setVideoTap(nil)
            vertical?.stop()
            replay?.stop()
            clip?.stop()
            write(error: message)
            close()
            onEnd?(message)
            return
        }
        retries += 1
        waitingToRetry = true
        state = "reconnecting"
        write()
        let delay = min(8, 1 << min(3, retries - 1))
        queue.asyncAfter(deadline: .now() + .seconds(delay)) { [weak self] in
            guard let self = self else { return }
            self.waitingToRetry = false
            guard !self.stopped else { return }
            self.connection.connect(self.url)
        }
    }

    /// The volumes the app sets (lib/stream_out.dart), also while streaming.
    private func readLevels() {
        guard let changed = (try? FileManager.default.attributesOfItem(atPath: levelsFile.path))?[.modificationDate] as? Date,
              changed != levelsChanged else { return }
        levelsChanged = changed
        guard let data = try? Data(contentsOf: levelsFile),
              let map = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return }
        voice.setLevels(voice: (map["voice"] as? NSNumber)?.floatValue ?? 1, sound: (map["sound"] as? NSNumber)?.floatValue ?? 1)
        ScreenFrame.flipped = (map["flip"] as? NSNumber)?.boolValue ?? false
    }

    /// How the stream ran, every two seconds, for the app's performance report (lib/performance.dart): frames, the
    /// time to draw them, encoder and socket activity, memory and heat. Started fresh with
    /// each stream. Compact older samples periodically to bound file size.
    private func writeStats(header: String? = nil) {
        let time = statsClock.string(from: Date())
        if let header = header {
            try? "Stream started \(time): \(header)\n".write(to: statsFile, atomically: true, encoding: .utf8)
            statsLines = 0
            statsTime = CACurrentMediaTime()
            uploaded = connection.totalBytesOut
            return
        }
        let queued = max(0, connection.broadcastQueueBytes)
        let stalled = state == "live" && backlog.stalled(bytes: queued, bitrate: bitrate)
        if state == "live", backlog.recovered { BroadcastMeter.shared.recoverAfterUpload() }
        if stalled {
            connection.disconnectStalledBroadcast(threshold: Int64(bitrate) / 4)
        } else if state == "live", queued < Int64(bitrate) / 8 {
            if let since = healthySince, CACurrentMediaTime() - since >= 30 { retries = 0 }
        } else {
            healthySince = CACurrentMediaTime()
        }
        let now = CACurrentMediaTime()
        let seconds = max(now - statsTime, 0.001)
        statsTime = now
        let bytes = connection.totalBytesOut
        let upload = Double(max(0, bytes - uploaded)) * 8 / seconds / 1e6
        uploaded = bytes
        let s = picture.takeStats()
        let encoder = BroadcastMeter.shared.report(seconds: seconds)
        let heat: String
        switch ProcessInfo.processInfo.thermalState {
        case .nominal: heat = "normal"
        case .fair: heat = "warm"
        case .serious: heat = "hot"
        case .critical: heat = "too hot"
        @unknown default: heat = "?"
        }
        var verticalDetails = ""
        var verticalIssue = false
        if let vertical {
            let draw = vertical.picture.takeStats()
            let counts = vertical.output.takeCounts()
            verticalIssue = draw.issue || counts.dropped > 0
            verticalDetails = String(format: " | vertical drawn %.1f fps, encoded %.1f fps, dropped %d, draw %.1f ms avg, %.1f ms peak",
                Double(draw.framesOut) / seconds, Double(counts.frames) / seconds, counts.dropped, draw.drawAverage, draw.drawWorst)
                + " | " + draw.cadence
        }
        let incident = verticalIssue || (!local && state != "live") || queued >= Int64(bitrate) / 8 || s.drawWorst > 2000 / Double(fps)
            || s.issue || encoder.issue || heat == "hot" || heat == "too hot"
        let line = String(format: "%@ | %@ | in %.1f fps | drawn %.1f fps | %@ | draw %.1f ms, worst %.1f | RTMP %.1f Mbit/s, socket %.1f Mbit/s, queued %.0f KB | memory %.0f MB | heat %@",
                          time, state, Double(s.framesIn) / seconds, Double(s.framesOut) / seconds, encoder.text,
                          s.drawAverage, s.drawWorst, Double(stream.info.currentBytesPerSecond) * 8 / 1e6,
                          upload, Double(queued) / 1024, StreamOut.memoryMB(), heat)
            + " | " + s.cadence + verticalDetails + (incident ? " | incident" : "") + (stalled ? " (upload stalled)" : "") + "\n"
        var cameraText = ""
        for (i, camera) in cameras.enumerated() {
            cameraText += " | camera\(cameras.count > 1 ? " \(i + 1)" : ""): \(camera.report(seconds: seconds))"
        }
        let full = String(line.dropLast()) + " | " + voice.report() + cameraText + "\n"
        if statsLines >= 1800, let text = try? String(contentsOf: statsFile, encoding: .utf8) {
            let kept = compactBroadcast(text.split(separator: "\n").map(String.init))
            do {
                try (kept.joined(separator: "\n") + "\n").write(to: statsFile, atomically: true, encoding: .utf8)
                statsLines = kept.count - 1
            } catch { return }
        }
        guard let handle = try? FileHandle(forWritingTo: statsFile) else { return }
        defer { try? handle.close() }
        statsLines += 1
        handle.seekToEndOfFile()
        handle.write(Data(full.utf8))
    }

    /// The extension's own memory, as iOS counts it against its limit.
    static func memoryMB() -> Double {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
        let result = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) }
        }
        return result == KERN_SUCCESS ? Double(info.phys_footprint) / 1_048_576 : 0
    }

    private func write(error: String? = nil) {
        var map: [String: Any] = ["state": state, "at": Date().timeIntervalSince1970]
        if state == "live" { map["bitrate"] = Int(stream.info.currentBytesPerSecond) * 8 }
        if let clip { map["clip"] = clip.status }
        if let replay { map["replay"] = replay.status() }
        if let live = vertical?.output.live { map["verticalStatus"] = live.report() }
        if let error = error { map["error"] = error }
        if let data = try? JSONSerialization.data(withJSONObject: map) {
            try? data.write(to: statusFile, options: .atomic)
        }
    }
}

// ReplayKit hands the same frame to both scenes. Resolve orientation once, only
// after at least one scene accepts the timestamp and obtains an output buffer.
struct ScreenFrame {
    /// "Turn the picture around" in the app (stream_levels.json): half a turn on top of ReplayKit's orientation,
    /// for games that stay on one side while the phone is turned (rotation lock) and come out upside down.
    private static let flipLock = NSLock()
    private static var _flipped = false
    static var flipped: Bool {
        get { flipLock.lock(); defer { flipLock.unlock() }; return _flipped }
        set { flipLock.lock(); _flipped = newValue; flipLock.unlock() }
    }

    let sample: CMSampleBuffer
    let time: Double
    init(_ sample: CMSampleBuffer) {
        self.sample = sample
        time = CMSampleBufferGetPresentationTimeStamp(sample).seconds
    }

    private var oriented: CIImage?
    mutating func image(_ source: CVPixelBuffer) -> CIImage {
        if let oriented { return oriented }
        var image = CIImage(cvPixelBuffer: source)
        if let raw = CMGetAttachment(sample, key: RPVideoSampleOrientationKey as CFString, attachmentModeOut: nil) as? NSNumber,
           let orientation = CGImagePropertyOrientation(rawValue: raw.uint32Value), orientation != .up {
            image = image.oriented(orientation)
        }
        if ScreenFrame.flipped { image = image.oriented(.down) }
        oriented = image
        return image
    }
}

struct SceneFrame {
    let pixels: CVPixelBuffer
    let timestamp: CMTime
    let duration: CMTime
}

/// The stream's picture, drawn for each frame of the screen: turned the way the phone is held, filled into the
/// scene's size as chosen in the app (stretched, cropped or with black bars), with the overlay the app drew
/// (its pictures and text, stream_overlay.png in the app group) on top, and "Powered by Destinova" (stream_badge.png)
/// for 12 seconds every five minutes, from 30 seconds in. Drawn on the graphics chip with Core Image,
/// into the 4:2:0 frames the encoder takes, to limit the extension’s memory usage.
final class StreamPicture {
    private let size: CGSize
    private let fit: String
    let motionFilter: Bool
    private var coolingFrames = 0
    // Accessed only from ReplayKit's serial video callback. Keep encoding at the requested
    // cadence, using the existing low-cost renderer until heat has subsided for 10 seconds.
    private var nextHeatCheck = 0.0
    private var lightUntil = 0.0
    private var filtered = 0
    private var fallbackFrames = 0
    private let sceneLock = NSLock()
    private var overlay: CIImage?
    private let badge: CIImage?
    let alerts: StreamAlerts?
    /// Live cameras (VDO.Ninja), drawn over the screen and under the layout.
    private(set) var cameras: [CameraInset]
    /// Where the screen goes (a source in the app's scene), in pixels from the top left: nil fills the picture, an
    /// empty rect hides the screen (black).
    private var screen: CGRect?
    private var firstFrame: Double?
    private let black: CIImage
    // Convert tagged inputs (including P3 screens) to SDR Rec. 709 before the NV12 conversion.
    static let colorSpace = CGColorSpace(name: CGColorSpace.itur_709) ?? CGColorSpaceCreateDeviceRGB()
    private static let sharedContext: CIContext = {
        let options: [CIContextOption: Any] = [.workingColorSpace: StreamPicture.colorSpace,
            .outputColorSpace: StreamPicture.colorSpace, .cacheIntermediates: false, .workingFormat: CIFormat.RGBA8.rawValue]
        if let device = MTLCreateSystemDefaultDevice() { return CIContext(mtlDevice: device, options: options) }
        return CIContext(options: options)
    }()
    private var context: CIContext { Self.sharedContext }
    // Only the primary scene clears the shared context, before either draw.
    var onTrim: (() -> Void)?
    private var trimRequested = false
    private var pressureEvents = 0

    private var pool: CVPixelBufferPool?
    private var covers = false
    // At most this many frames waiting in the encoder: when it falls behind, a frame is skipped instead of memory
    // growing (iOS closes the extension when it uses too much).
    private let poolLimit: CFDictionary
    private var format: CMVideoFormatDescription?

    /// [overlay]: the picture and where it goes in the stream, in pixels from the top left.
    init(width: Int, height: Int, motionFilter: Bool, fit: String, overlay: (URL, CGRect)?, badge: (URL, CGRect)?, alerts: StreamAlerts?,
         cameras: [CameraInset] = [], screen: CGRect? = nil, bufferLimit: Int = 8) {
        self.screen = screen
        poolLimit = [kCVPixelBufferPoolAllocationThresholdKey as String: bufferLimit] as CFDictionary
        size = CGSize(width: width, height: height)
        self.alerts = alerts
        self.cameras = cameras
        self.fit = fit
        self.motionFilter = motionFilter
        black = CIImage(color: CIColor(red: 0, green: 0, blue: 0)).cropped(to: CGRect(origin: .zero, size: size))
        self.overlay = StreamPicture.load(overlay, height: size.height)
        self.badge = StreamPicture.load(badge, height: size.height)
        let attributes: [String: Any] = [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            kCVPixelBufferMetalCompatibilityKey as String: true,
            kCVPixelBufferWidthKey as String: width,
            kCVPixelBufferHeightKey as String: height,
            kCVPixelBufferIOSurfacePropertiesKey as String: [String: Any](),
        ]
        CVPixelBufferPoolCreate(kCFAllocatorDefault, nil, attributes as CFDictionary, &pool)
        // The screen fills the whole picture (stretched or cropped): no black behind it to draw.
        covers = fit != "bars"
    }

    func requestTrim() {
        statsLock.lock()
        trimRequested = true
        pressureEvents += 1
        statsLock.unlock()
    }

    func flushPool() {
        if let pool { CVPixelBufferPoolFlush(pool, .excessBuffers) }
    }

    // Called on the stream queue, like camera stats and shutdown. ReplayKit draws on another thread.
    func clearCameraLayers() {
        sceneLock.lock()
        let current = cameras
        sceneLock.unlock()
        current.forEach { $0.resize.clearLayer() }
    }

    func applyScene(_ map: [String: Any], registry: inout CameraInset.Registry) {
        var next: CIImage?
        if let png = map["overlay"] as? Data {
            guard let r = map["overlayRect"] as? [NSNumber], r.count == 4,
                  let image = CIImage(data: png) else { return }
            next = Self.place(image, rect: CGRect(x: r[0].doubleValue, y: r[1].doubleValue,
                                                  width: r[2].doubleValue, height: r[3].doubleValue), height: size.height)
        }
        let updated = (map["cameras"] as? [[String: Any]] ?? []).compactMap {
            CameraInset(config: $0, canvas: size, registry: &registry)
        }
        let place = Self.rect(map["screenRect"])
        sceneLock.lock()
        overlay = next
        cameras = updated
        screen = place
        sceneLock.unlock()
    }

    /// [x, y, width, height] from the app.
    static func rect(_ value: Any?) -> CGRect? {
        guard let r = value as? [NSNumber], r.count == 4 else { return nil }
        return CGRect(x: r[0].doubleValue, y: r[1].doubleValue, width: r[2].doubleValue, height: r[3].doubleValue)
    }

    /// A picture the app drew, put in its place ([layer]: the file, and where it goes in pixels from the top left).
    private static func load(_ layer: (URL, CGRect)?, height: CGFloat) -> CIImage? {
        guard let layer = layer, layer.1.width > 0, layer.1.height > 0,
              let image = CIImage(contentsOf: layer.0),
              image.extent.width > 0, image.extent.height > 0 else { return nil }
        return place(image, rect: layer.1, height: height)
    }

    private static func place(_ image: CIImage, rect: CGRect, height: CGFloat) -> CIImage {
        let e = image.extent
        // Core Image counts from the bottom left.
        return image.transformed(by: CGAffineTransform(translationX: -e.minX, y: -e.minY)
            .concatenating(CGAffineTransform(scaleX: rect.width / e.width, y: rect.height / e.height))
            .concatenating(CGAffineTransform(translationX: rect.minX, y: height - rect.maxY)))
    }

    /// Where the badge is in its showing at [time] seconds into the stream: nil when hidden, else the seconds since it
    /// came in. 12 seconds every five minutes, from 30 seconds in.
    private static func badgeTime(at time: Double) -> Double? {
        guard time >= 30 else { return nil }
        let t = (time - 30).truncatingRemainder(dividingBy: 300)
        return t < badgeLength ? t : nil
    }
    private static let badgeLength = 12.0

    // Warm up the fade and sweep kernels on the small badge, before the first live frame.
    func prepareBadge(fallback: StreamPicture?) {
        guard let badge = badge ?? fallback?.badge else { return }
        autoreleasepool {
            for t in [0.35, 1.3] {
                let image = badgeFrame(badge, at: t)
                _ = context.createCGImage(image, from: image.extent.integral)
            }
        }
    }

    /// The badge as it looks [t] seconds into its showing: it slides in from the right and fades in (0.7 s, easing
    /// out), a light sweeps across it once, and it slides back out and fades at the end.
    private func badgeFrame(_ badge: CIImage, at t: Double) -> CIImage {
        func easeOut(_ x: Double) -> Double { 1 - pow(1 - max(0, min(1, x)), 3) }
        let enter = easeOut(t / 0.7), leave = easeOut((StreamPicture.badgeLength - t) / 0.6)
        let shown = CGFloat(min(enter, leave))
        let e = badge.extent
        var image = badge.transformed(by: CGAffineTransform(translationX: (1 - shown) * e.height * 0.6, y: 0))
        // The light: a soft white band across the card, from 0.8 s to 1.8 s, only where the card is.
        let sweep = (t - 0.8) / 1.0
        if sweep > 0, sweep < 1 {
            let x = image.extent.minX + CGFloat(sweep) * (image.extent.width + e.height * 2) - e.height
            let middle = CIFilter(name: "CISmoothLinearGradient", parameters: [
                "inputPoint0": CIVector(x: x - e.height * 0.5, y: 0),
                "inputPoint1": CIVector(x: x, y: 0),
                "inputColor0": CIColor(red: 1, green: 1, blue: 1, alpha: 0),
                "inputColor1": CIColor(red: 1, green: 1, blue: 1, alpha: 0.22),
            ])?.outputImage
            let after = CIFilter(name: "CISmoothLinearGradient", parameters: [
                "inputPoint0": CIVector(x: x, y: 0),
                "inputPoint1": CIVector(x: x + e.height * 0.5, y: 0),
                "inputColor0": CIColor(red: 1, green: 1, blue: 1, alpha: 0.22),
                "inputColor1": CIColor(red: 1, green: 1, blue: 1, alpha: 0),
            ])?.outputImage
            if let middle = middle, let after = after {
                let light = middle.cropped(to: CGRect(x: x - e.height * 0.5, y: image.extent.minY, width: e.height * 0.5, height: image.extent.height))
                    .composited(over: after.cropped(to: CGRect(x: x, y: image.extent.minY, width: e.height * 0.5, height: image.extent.height)))
                // Only on the card itself (its own transparency), added on top.
                let onCard = light.applyingFilter("CISourceInCompositing", parameters: [kCIInputBackgroundImageKey: image])
                image = onCard.applyingFilter("CIAdditionCompositing", parameters: [kCIInputBackgroundImageKey: image])
                    .cropped(to: image.extent)
            }
        }
        if shown < 1 {
            image = image.applyingFilter("CIColorMatrix", parameters: [
                "inputRVector": CIVector(x: shown, y: 0, z: 0, w: 0),
                "inputGVector": CIVector(x: 0, y: shown, z: 0, w: 0),
                "inputBVector": CIVector(x: 0, y: 0, z: shown, w: 0),
                "inputAVector": CIVector(x: 0, y: 0, z: 0, w: shown),
            ])
        }
        return image
    }

    /// The frame to send for this frame of the screen; nil to skip it.
    // ReplayKit serializes sample callbacks. The reporting timer reads counters under statsLock.
    private var cadence = BroadcastCadence()
    private var motion = ScreenMotion()

    private func sampleMotion(_ buffer: CVPixelBuffer) {
        let format = CVPixelBufferGetPixelFormatType(buffer)
        let bgra = format == kCVPixelFormatType_32BGRA
        guard bgra || format == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange ||
            format == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange else { return }
        guard CVPixelBufferLockBaseAddress(buffer, .readOnly) == kCVReturnSuccess else { return }
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        let base = bgra ? CVPixelBufferGetBaseAddress(buffer) : CVPixelBufferGetBaseAddressOfPlane(buffer, 0)
        guard let pixels = base?.assumingMemoryBound(to: UInt8.self) else { return }
        let row = bgra ? CVPixelBufferGetBytesPerRow(buffer) : CVPixelBufferGetBytesPerRowOfPlane(buffer, 0)
        let w = CVPixelBufferGetWidth(buffer), h = CVPixelBufferGetHeight(buffer)
        statsLock.lock()
        motion.sample { x, y in
            let offset = ((2 * y + 1) * h / 18) * row + ((2 * x + 1) * w / 32) * (bgra ? 4 : 1)
            if !bgra { return Int(pixels[offset]) }
            return (Int(pixels[offset]) + 2 * Int(pixels[offset + 1]) + Int(pixels[offset + 2])) / 4
        }
        statsLock.unlock()
    }
    private let statsLock = NSLock()
    private var framesIn = 0, framesOut = 0, drawTotal = 0.0, drawWorst = 0.0

    /// The counts since the last call: frames in and out, and the average and worst drawing time (ms).
    func takeStats() -> (framesIn: Int, framesOut: Int, drawAverage: Double, drawWorst: Double, cadence: String, issue: Bool) {
        statsLock.lock()
        defer {
            framesIn = 0
            framesOut = 0
            drawTotal = 0
            drawWorst = 0
            pressureEvents = 0
            filtered = 0
            fallbackFrames = 0
            statsLock.unlock()
        }
        let issue = cadence.hasIssue || pressureEvents > 0
        let details = cadence.report() + " | " + motion.report() + " | memory warnings " + String(pressureEvents)
            + ", filtered " + String(filtered) + ", lighter scaling " + String(fallbackFrames)
        return (framesIn, framesOut, framesOut > 0 ? drawTotal / Double(framesOut) : 0, drawWorst, details, issue)
    }

    func draw(_ sample: inout ScreenFrame, fps: Int, render: Bool = true) -> SceneFrame? {
        let began = CACurrentMediaTime()
        statsLock.lock()
        framesIn += 1
        let timestamp = cadence.accept(sample.time, fps: fps)
        let trim = trimRequested
        if timestamp != nil { trimRequested = false }
        statsLock.unlock()
        guard let timestamp = timestamp else { return nil }
        // Keep cadence and badge timing on the capture clock during reconnects.
        if !render {
            if firstFrame == nil { firstFrame = sample.time }
            return nil
        }
        if trim {
            flushPool()
            context.clearCaches()
            onTrim?()
        }
        let made = autoreleasepool { drawFrame(&sample, timestamp: timestamp, fps: fps) }
        if made == nil {
            statsLock.lock()
            cadence.drawFailures += 1
            statsLock.unlock()
        } else {
            let ms = (CACurrentMediaTime() - began) * 1000
            statsLock.lock()
            // Reduce work briefly after a long render. Never change the frame rate or bitrate.
            if ms > 1500 / Double(fps) { coolingFrames = fps / 2 }
            framesOut += 1
            drawTotal += ms
            drawWorst = max(drawWorst, ms)
            statsLock.unlock()
        }
        return made
    }

    // A unit-sum kernel on the screen only. The camera, text and overlays stay unfiltered.
    private static let motionWeights = CIVector(values: [0, 0.06, 0, 0.06, 0.76, 0.06, 0, 0.06, 0], count: 9)

    // Lanczos scaling (sharper) where the graphics chip has room for it at 60 fps; plain scaling on older devices.
    static let sharpScaling = ProcessInfo.processInfo.physicalMemory >= 6 << 30

    private func drawFrame(_ sample: inout ScreenFrame, timestamp: Double, fps: Int) -> SceneFrame? {
        guard let source = CMSampleBufferGetImageBuffer(sample.sample), let pool else { return nil }
        var made: CVPixelBuffer?
        guard CVPixelBufferPoolCreatePixelBufferWithAuxAttributes(kCFAllocatorDefault, pool, poolLimit, &made) == kCVReturnSuccess,
              let out = made else { return nil }
        let wallTime = CACurrentMediaTime()
        if wallTime >= nextHeatCheck {
            nextHeatCheck = wallTime + 1
            let heat = ProcessInfo.processInfo.thermalState
            if heat == .serious || heat == .critical { lightUntil = wallTime + 10 }
        }
        let light = coolingFrames > 0 || wallTime < lightUntil
        if coolingFrames > 0 { coolingFrames -= 1 }
        // Locking the source for CPU reads can block on the GPU. Skip it when the
        // motion filter cannot be applied, including during thermal recovery.
        if motionFilter && !light { sampleMotion(source) }
        var image = sample.image(source)
        let e = image.extent
        guard e.width > 0, e.height > 0 else { return nil }
        var sx = size.width / e.width, sy = size.height / e.height
        switch fit {
        case "crop": sx = max(sx, sy); sy = sx
        case "bars": sx = min(sx, sy); sy = sx
        default: break // "stretch": the whole screen fills the picture
        }
        let w = e.width * sx, h = e.height * sy
        // Lanczos: sharper than the usual scaling, above all when a smaller screen is sent at 1440p.
        image = image.transformed(by: CGAffineTransform(translationX: -e.minX, y: -e.minY))
        var smooth = false
        if motionFilter {
            statsLock.lock()
            smooth = motion.moving
            statsLock.unlock()
        }
        if smooth || light {
            // Avoid amplifying fine moving textures with Lanczos. Spend fewer bits
            // on shimmer so the encoder can preserve larger shapes and edges.
            image = image.transformed(by: CGAffineTransform(scaleX: sx, y: sy),
                                      highQualityDownsample: !light && min(sx, sy) < 0.8)
            if smooth && !light {
                let bounds = image.extent
                image = image.clampedToExtent().applyingFilter("CIConvolution3X3", parameters: [
                    "inputWeights": StreamPicture.motionWeights, "inputBias": 0
                ]).cropped(to: bounds)
            }
            statsLock.lock()
            if light { fallbackFrames += 1 } else { filtered += 1 }
            statsLock.unlock()
        } else if sx == 1, sy == 1 {
            // Already the right size.
        } else if StreamPicture.sharpScaling {
            // Extend the edge before filtering so a moving border never blends with transparent black.
            image = image.clampedToExtent()
                .applyingFilter("CILanczosScaleTransform", parameters: [kCIInputScaleKey: sy, kCIInputAspectRatioKey: sx / sy])
                .cropped(to: CGRect(x: 0, y: 0, width: w, height: h))
        } else {
            image = image.transformed(by: CGAffineTransform(scaleX: sx, y: sy))
        }
        let scaled = image.extent
        image = image.transformed(by: CGAffineTransform(translationX: (size.width - w) / 2 - scaled.minX, y: (size.height - h) / 2 - scaled.minY))
        var picture = covers ? image.cropped(to: CGRect(origin: .zero, size: size)) : image.composited(over: black)
        sceneLock.lock()
        let currentCameras = cameras, currentOverlay = overlay, currentScreen = screen
        sceneLock.unlock()
        if let r = currentScreen, r != CGRect(origin: .zero, size: size) {
            if r.width < 1 || r.height < 1 {
                picture = black
            } else {
                // The whole fitted screen, shrunk or moved into its place. The app counts from the top left, Core
                // Image from the bottom left.
                picture = picture
                    .transformed(by: CGAffineTransform(scaleX: r.width / size.width, y: r.height / size.height)
                        .concatenating(CGAffineTransform(translationX: r.minX, y: size.height - r.maxY)))
                    .cropped(to: CGRect(origin: .zero, size: size))
                    .composited(over: black)
            }
        }
        for camera in currentCameras {
            if let live = camera.layer(context: context) { picture = live.composited(over: picture) }
        }
        if let overlay = currentOverlay { picture = overlay.composited(over: picture) }
        let now = sample.time
        if now.isFinite, firstFrame == nil { firstFrame = now }
        let elapsed = now.isFinite ? now - (firstFrame ?? now) : 0
        if let badge = badge, let t = StreamPicture.badgeTime(at: elapsed) {
            let layer = t >= 1.8 && t <= StreamPicture.badgeLength - 0.6 ? badge : badgeFrame(badge, at: t)
            picture = layer.composited(over: picture)
        }
        if let chat = alerts?.chatLayer(at: elapsed) { picture = chat.composited(over: picture) }
        if let pop = alerts?.layer(at: elapsed) { picture = pop.composited(over: picture) }
        CVBufferSetAttachment(out, kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_ITU_R_709_2, .shouldPropagate)
        CVBufferSetAttachment(out, kCVImageBufferTransferFunctionKey, kCVImageBufferTransferFunction_ITU_R_709_2, .shouldPropagate)
        CVBufferSetAttachment(out, kCVImageBufferYCbCrMatrixKey, kCVImageBufferYCbCrMatrix_ITU_R_709_2, .shouldPropagate)
        context.render(picture, to: out, bounds: CGRect(origin: .zero, size: size), colorSpace: StreamPicture.colorSpace)
        return SceneFrame(pixels: out, timestamp: CMTime(seconds: timestamp, preferredTimescale: 60000),
                          duration: CMTime(value: 1, timescale: CMTimeScale(fps)))
    }

    // Only the HaishinKit input needs a sample wrapper. The vertical encoder takes NV12 directly.
    func drawSample(_ sample: inout ScreenFrame, fps: Int) -> CMSampleBuffer? {
        guard let frame = draw(&sample, fps: fps) else { return nil }
        let out = frame.pixels
        if format == nil {
            CMVideoFormatDescriptionCreateForImageBuffer(allocator: kCFAllocatorDefault, imageBuffer: out, formatDescriptionOut: &format)
        }
        guard let format = format else { return nil }
        var timing = CMSampleTimingInfo(duration: frame.duration, presentationTimeStamp: frame.timestamp,
                                        decodeTimeStamp: .invalid)
        var result: CMSampleBuffer?
        CMSampleBufferCreateReadyWithImageBuffer(
            allocator: kCFAllocatorDefault, imageBuffer: out, formatDescription: format, sampleTiming: &timing, sampleBufferOut: &result)
        return result
    }
}

// The registry lives only while constructing the two scenes. Decode once per
// source and resize once per exact pixel size, regardless of placement.
final class CameraInset {
    struct SourceID: Hashable {
        let view: String
        let password: String
    }

    struct ResizeID: Hashable {
        let source: SourceID
        let width: CGFloat
        let height: CGFloat
    }

    struct Registry {
        var sources = [SourceID: StreamCamera]()
        var resizes = [ResizeID: CameraResize]()
    }

    let id: SourceID
    let source: StreamCamera
    let resize: CameraResize
    private let offset: CGAffineTransform

    init?(config: [String: Any], canvas: CGSize, registry: inout Registry) {
        guard let view = config["view"] as? String, !view.isEmpty,
              let r = config["rect"] as? [NSNumber], r.count == 4 else { return nil }
        let rect = CGRect(x: r[0].doubleValue, y: r[1].doubleValue,
                          width: r[2].doubleValue, height: r[3].doubleValue)
        guard rect.size.width > 0, rect.size.height > 0,
              !rect.intersection(CGRect(origin: .zero, size: canvas)).isEmpty else { return nil }
        id = SourceID(view: view, password: config["password"] as? String ?? "")
        source = registry.sources[id] ?? StreamCamera(view: view, password: id.password)
        registry.sources[id] = source
        let key = ResizeID(source: id, width: rect.width, height: rect.height)
        resize = registry.resizes[key] ?? CameraResize(size: rect.size)
        registry.resizes[key] = resize
        offset = CGAffineTransform(translationX: rect.minX, y: canvas.height - rect.maxY)
    }

    func layer(context: CIContext) -> CIImage? {
        resize.layer(source: source, context: context)?.transformed(by: offset)
    }
}

final class CameraResize {
    private let rect: CGRect
    private let frameLock = NSLock()

    init(size: CGSize) { rect = CGRect(origin: .zero, size: size) }

    private let resizeQueue = DispatchQueue(label: "com.destinovacall.app.broadcast.inset", qos: .userInitiated)
    private static let insetLimit = [kCVPixelBufferPoolAllocationThresholdKey as String: 3] as CFDictionary
    private var insetPool: CVPixelBufferPool?
    private var resizing = false
    private var trimGeneration: UInt64 = 0
    private var cachedGeneration: UInt64 = 0
    private var cachedLayer: CIImage?

    func clearLayer() {
        frameLock.lock()
        trimGeneration &+= 1
        cachedLayer = nil
        frameLock.unlock()
        resizeQueue.async { [weak self] in self?.insetPool = nil }
    }

    /// The newest frame, filling the camera's box. Nil before the first one.
    func layer(source: StreamCamera, context: CIContext) -> CIImage? {
        let (image, version) = source.snapshot()
        frameLock.lock()
        let ready = cachedLayer
        let reuse = resizing || (cachedGeneration == version && ready != nil)
        frameLock.unlock()
        guard let image else { return nil }
        if reuse, let ready { return ready }
        let e = image.extent
        guard e.width > 0, e.height > 0 else { return nil }
        let scale = max(rect.width / e.width, rect.height / e.height)
        let w = e.width * scale, h = e.height * scale
        let local = rect
        let scaled = image.transformed(by: CGAffineTransform(translationX: -e.minX, y: -e.minY))
            .transformed(by: CGAffineTransform(scaleX: scale, y: scale), highQualityDownsample: scale < 0.75)
            .transformed(by: CGAffineTransform(translationX: (rect.width - w) / 2, y: (rect.height - h) / 2))
            .cropped(to: local)
        // A single outstanding resize, never a queue of decoded camera frames.
        // Keep displaying the last completed inset while the next one is prepared.
        guard !reuse, scale < 1, rect.width * rect.height <= 960 * 540 else {
            return scaled
        }
        frameLock.lock()
        resizing = true
        let generation = trimGeneration
        frameLock.unlock()
        resizeQueue.async { [weak self] in
            guard let self else { return }
            defer {
                self.frameLock.lock()
                self.resizing = false
                self.frameLock.unlock()
            }
            if self.insetPool == nil {
                let attrs: [String: Any] = [
                    kCVPixelBufferIOSurfacePropertiesKey as String: [String: Any](),
                    kCVPixelBufferMetalCompatibilityKey as String: true,
                    kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
                    kCVPixelBufferWidthKey as String: Int(local.width),
                    kCVPixelBufferHeightKey as String: Int(local.height)
                ]
                CVPixelBufferPoolCreate(kCFAllocatorDefault, nil, attrs as CFDictionary, &self.insetPool)
            }
            var buffer: CVPixelBuffer?
            guard let pool = self.insetPool,
                  CVPixelBufferPoolCreatePixelBufferWithAuxAttributes(kCFAllocatorDefault, pool, Self.insetLimit, &buffer) == kCVReturnSuccess,
                  let inset = buffer else { return }
            context.render(scaled, to: inset, bounds: local, colorSpace: StreamPicture.colorSpace)
            let layer = CIImage(cvPixelBuffer: inset, options: [.colorSpace: StreamPicture.colorSpace])
            self.frameLock.lock()
            // A GPU job submitted before a memory warning must not refill the cache.
            if self.trimGeneration == generation {
                self.cachedLayer = layer
                self.cachedGeneration = version
            }
            self.frameLock.unlock()
        }
        return ready ?? scaled
    }
}

/// A live webcam on the stream from VDO.Ninja (the layout's "Live camera", lib/stream_overlay.dart): this extension
/// asks VDO.Ninja's server for the camera as a viewer would (as its own Raspberry Ninja does: a "play" request over
/// its WebSocket, the camera's offer, our answer, with the default end-to-end encryption of those messages), receives
/// the video over WebRTC, and keeps the newest frame, which StreamPicture draws into the camera's box (filled, cut to
/// fit). Sound from the camera is turned off. Tries again every few seconds when the camera isn't there or drops.
final class StreamCamera: NSObject, RTCPeerConnectionDelegate, RTCVideoRenderer, RTCDataChannelDelegate, URLSessionWebSocketDelegate {
    private static let factory: RTCPeerConnectionFactory = {
        RTCInitializeSSL()
        // No sound from the camera: WebRTC mustn't take over the extension's audio.
        let audio = RTCAudioSession.sharedInstance()
        audio.useManualAudio = true
        audio.isAudioEnabled = false
        return RTCPeerConnectionFactory(encoderFactory: RTCDefaultVideoEncoderFactory(), decoderFactory: RTCDefaultVideoDecoderFactory())
    }()

    private let streamID: String
    private let phrase: String? // password + salt, for the encrypted messages
    private let queue = DispatchQueue(label: "com.destinovacall.app.broadcast.camera")
    private var session: URLSession?
    private var socket: URLSessionWebSocketTask?
    private var peer: RTCPeerConnection?
    private var peerUUID: String?
    private var peerSession: String?
    private var track: RTCVideoTrack?
    private var channel: RTCDataChannel?
    private var stopped = false
    // For the stream's stats (stream_stats.txt): how far the camera got.
    private(set) var status = "connecting"
    private var frames = 0
    private var asked = 0.0
    private var timer: DispatchSourceTimer?
    private var convertedFrames = 0
    private var conversionNs: UInt64 = 0
    private var nv12Pool: CVPixelBufferPool?
    private var nv12Size = CGSize.zero
    private let frameLock = NSLock()
    private var latest: CIImage?
    private var generation: UInt64 = 0
    func snapshot() -> (CIImage?, UInt64) {
        frameLock.lock()
        defer { frameLock.unlock() }
        return (latest, generation)
    }

    init(view: String, password: String) {
        let salt = "vdo.ninja"
        if password.isEmpty {
            streamID = view
            phrase = nil
        } else {
            // VDO.Ninja adds the first 6 hex digits of SHA-256(password + salt) to the id.
            let hash = SHA256.hash(data: Data((password + salt).utf8)).map { String(format: "%02x", $0) }.joined()
            streamID = view + hash.prefix(6)
            phrase = password + salt
        }
        super.init()
    }

    func start() {
        queue.async {
            self.connect()
            // Asks again while the camera isn't playing (it may not be on yet), and reconnects a dropped socket.
            let timer = DispatchSource.makeTimerSource(queue: self.queue)
            timer.schedule(deadline: .now() + 8, repeating: 8)
            timer.setEventHandler { [weak self] in self?.check() }
            timer.resume()
            self.timer = timer
        }
    }

    func stop() {
        queue.sync {
            stopped = true
            timer?.cancel()
            timer = nil
            closePeer()
            socket?.cancel(with: .goingAway, reason: nil)
            socket = nil
            session?.invalidateAndCancel()
            session = nil
        }
        frameLock.lock()
        latest = nil
        frameLock.unlock()
    }

    // MARK: Signalling (VDO.Ninja's WebSocket)

    private func connect() {
        guard !stopped, let url = URL(string: "wss://wss.vdo.ninja:443") else { return }
        if session == nil { session = URLSession(configuration: .default, delegate: self, delegateQueue: nil) }
        let socket = session!.webSocketTask(with: url)
        self.socket = socket
        socket.resume()
        receive(on: socket)
        askToPlay()
    }

    private func askToPlay() {
        asked = CACurrentMediaTime()
        send(["request": "play", "streamID": streamID])
    }

    private func check() {
        guard !stopped else { return }
        if socket == nil || socket?.state != .running {
            closePeer()
            connect()
            return
        }
        if peer == nil && status == "connecting" { status = "waiting for the camera (is VDO.Ninja open on it?)" }
        // No picture yet, and nothing connected: ask again.
        let state = peer?.connectionState
        if peer == nil || state == .failed || state == .closed || state == .disconnected {
            if state == .failed || state == .closed { closePeer() }
            if CACurrentMediaTime() - asked > 7 { askToPlay() }
        }
    }

    private func receive(on socket: URLSessionWebSocketTask) {
        socket.receive { [weak self] result in
            guard let self = self else { return }
            self.queue.async {
                guard !self.stopped, socket === self.socket else { return }
                switch result {
                case .success(let message):
                    switch message {
                    case .string(let text): self.handle(text)
                    case .data(let data): self.handle(String(decoding: data, as: UTF8.self))
                    @unknown default: break
                    }
                    self.receive(on: socket)
                case .failure:
                    self.status = "can't reach VDO.Ninja"
                    self.socket = nil
                }
            }
        }
    }

    private func send(_ message: [String: Any]) {
        guard let socket = socket, let data = try? JSONSerialization.data(withJSONObject: message),
              let text = String(data: data, encoding: .utf8) else { return }
        socket.send(.string(text)) { _ in }
    }

    /// Encrypts [key]'s value as VDO.Ninja does (AES-256-CBC of its JSON, key SHA-256(password + salt), hex), adding
    /// "vector"; left as it is without a password.
    private func sealed(_ message: [String: Any], key: String) -> [String: Any] {
        guard let phrase = phrase, let value = message[key],
              let json = try? JSONSerialization.data(withJSONObject: value, options: .fragmentsAllowed) else { return message }
        let iv = Data((0..<16).map { _ in UInt8.random(in: 0...255) })
        guard let out = StreamCamera.aes(json, phrase: phrase, iv: iv, encrypt: true) else { return message }
        var m = message
        m[key] = StreamCamera.hex(out)
        m["vector"] = StreamCamera.hex(iv)
        return m
    }

    private func opened(_ message: [String: Any], key: String) -> Any? {
        guard let value = message[key] else { return nil }
        guard let vector = message["vector"] as? String else { return value }
        guard let phrase = phrase, let text = value as? String, let data = StreamCamera.unhex(text), let iv = StreamCamera.unhex(vector),
              let plain = StreamCamera.aes(data, phrase: phrase, iv: iv, encrypt: false) else { return nil }
        return try? JSONSerialization.jsonObject(with: plain, options: .fragmentsAllowed)
    }

    private static func aes(_ data: Data, phrase: String, iv: Data, encrypt: Bool) -> Data? {
        let key = Data(SHA256.hash(data: Data(phrase.utf8)))
        var out = Data(count: data.count + kCCBlockSizeAES128)
        var moved = 0
        let outCount = out.count
        let status = out.withUnsafeMutableBytes { o in
            data.withUnsafeBytes { d in
                iv.withUnsafeBytes { v in
                    key.withUnsafeBytes { k in
                        CCCrypt(CCOperation(encrypt ? kCCEncrypt : kCCDecrypt), CCAlgorithm(kCCAlgorithmAES),
                                CCOptions(kCCOptionPKCS7Padding), k.baseAddress, kCCKeySizeAES256, v.baseAddress,
                                d.baseAddress, data.count, o.baseAddress, outCount, &moved)
                    }
                }
            }
        }
        guard status == kCCSuccess else { return nil }
        return out.prefix(moved)
    }

    private static func hex(_ data: Data) -> String { data.map { String(format: "%02x", $0) }.joined() }

    private static func unhex(_ text: String) -> Data? {
        var data = Data(capacity: text.count / 2)
        var index = text.startIndex
        while index < text.endIndex {
            let next = text.index(index, offsetBy: 2, limitedBy: text.endIndex) ?? text.endIndex
            guard let byte = UInt8(text[index..<next], radix: 16) else { return nil }
            data.append(byte)
            index = next
        }
        return data
    }

    private func handle(_ text: String) {
        guard let data = text.data(using: .utf8),
              let message = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return }
        let uuid = message["UUID"] as? String
        if message["description"] != nil {
            guard let description = opened(message, key: "description") as? [String: Any],
                  description["type"] as? String == "offer", let sdp = description["sdp"] as? String, let uuid = uuid else { return }
            status = "camera found, connecting"
            answer(offer: sdp, uuid: uuid, session: message["session"] as? String)
        } else if message["candidates"] != nil || message["candidate"] != nil {
            guard uuid == nil || uuid == peerUUID else { return }
            let value = opened(message, key: message["candidates"] != nil ? "candidates" : "candidate")
            let list = value as? [[String: Any]] ?? (value as? [String: Any]).map { [$0] } ?? []
            for c in list { addCandidate(c) }
        }
    }

    private func addCandidate(_ c: [String: Any]) {
        guard let peer = peer, let sdp = c["candidate"] as? String, !sdp.isEmpty else { return }
        let index = (c["sdpMLineIndex"] as? NSNumber)?.int32Value ?? 0
        peer.add(RTCIceCandidate(sdp: sdp, sdpMLineIndex: index, sdpMid: c["sdpMid"] as? String)) { _ in }
    }

    // MARK: WebRTC

    private func answer(offer sdp: String, uuid: String, session: String?) {
        closePeer()
        let config = RTCConfiguration()
        config.iceServers = [RTCIceServer(urlStrings: ["stun:stun.l.google.com:19302", "stun:stun.cloudflare.com:3478"])]
        config.sdpSemantics = .unifiedPlan
        config.continualGatheringPolicy = .gatherContinually
        let constraints = RTCMediaConstraints(mandatoryConstraints: nil, optionalConstraints: nil)
        guard let peer = StreamCamera.factory.peerConnection(with: config, constraints: constraints, delegate: self) else { return }
        self.peer = peer
        peerUUID = uuid
        peerSession = session
        peer.setRemoteDescription(RTCSessionDescription(type: .offer, sdp: sdp)) { [weak self] error in
            guard let self = self, error == nil else { return }
            let wanted = RTCMediaConstraints(mandatoryConstraints: ["OfferToReceiveVideo": "true", "OfferToReceiveAudio": "false"],
                                             optionalConstraints: nil)
            peer.answer(for: wanted) { [weak self] answer, _ in
                guard let self = self, let answer = answer else { return }
                peer.setLocalDescription(answer) { [weak self] error in
                    guard let self = self, error == nil else { return }
                    self.queue.async {
                        guard peer === self.peer else { return }
                        var message: [String: Any] = [
                            "description": ["type": "answer", "sdp": StreamCamera.preferH264(answer.sdp)],
                            "UUID": uuid,
                        ]
                        if let session = session { message["session"] = session }
                        self.send(self.sealed(message, key: "description"))
                    }
                }
            }
        }
    }

    /// H.264 first in what we answer, so the camera sends it: the phone decodes it in hardware, straight into the
    /// frames Core Image draws (VP8 or VP9 still work, decoded in software).
    private static func preferH264(_ sdp: String) -> String {
        var lines = sdp.components(separatedBy: "\r\n")
        var h264 = Set<String>()
        for line in lines where line.hasPrefix("a=rtpmap:") && line.contains(" H264/") {
            if let pt = line.dropFirst("a=rtpmap:".count).split(separator: " ").first { h264.insert(String(pt)) }
        }
        guard !h264.isEmpty, let i = lines.firstIndex(where: { $0.hasPrefix("m=video ") }) else { return sdp }
        var parts = lines[i].split(separator: " ").map(String.init)
        guard parts.count > 3 else { return sdp }
        let types = Array(parts[3...])
        parts = Array(parts[0..<3]) + types.filter { h264.contains($0) } + types.filter { !h264.contains($0) }
        lines[i] = parts.joined(separator: " ")
        return lines.joined(separator: "\r\n")
    }

    private func closePeer() {
        track?.remove(self)
        track = nil
        channel = nil
        peer?.close()
        peer = nil
        peerUUID = nil
        peerSession = nil
    }

    private func watch(_ track: RTCMediaStreamTrack?) {
        guard let video = track as? RTCVideoTrack else { return }
        queue.async {
            guard self.track !== video else { return }
            self.status = "video arriving"

            self.track?.remove(self)
            self.track = video
            video.add(self)
        }
    }

    func peerConnection(_ peerConnection: RTCPeerConnection, didAdd rtpReceiver: RTCRtpReceiver, streams mediaStreams: [RTCMediaStream]) {
        watch(rtpReceiver.track)
    }

    func peerConnection(_ peerConnection: RTCPeerConnection, didAdd stream: RTCMediaStream) {
        watch(stream.videoTracks.first)
    }

    func peerConnection(_ peerConnection: RTCPeerConnection, didGenerate candidate: RTCIceCandidate) {
        queue.async {
            guard peerConnection === self.peer, let uuid = self.peerUUID else { return }
            var c: [String: Any] = ["candidate": candidate.sdp, "sdpMLineIndex": candidate.sdpMLineIndex]
            if let mid = candidate.sdpMid { c["sdpMid"] = mid }
            var message: [String: Any] = ["candidates": [c], "UUID": uuid, "type": "remote"]
            if let session = self.peerSession { message["session"] = session }
            if let channel = self.channel, channel.readyState == .open {
                self.sendOver(channel, message)
            } else {
                self.send(self.sealed(message, key: "candidates"))
            }
        }
    }

    func peerConnection(_ peerConnection: RTCPeerConnection, didOpen dataChannel: RTCDataChannel) {
        dataChannel.delegate = self
        queue.async { if peerConnection === self.peer { self.channel = dataChannel } }
    }

    func peerConnection(_ peerConnection: RTCPeerConnection, didChange newState: RTCPeerConnectionState) {
        queue.async {
            guard peerConnection === self.peer else { return }
            switch newState {
            case .connected: self.status = self.frames > 0 ? "playing" : "connected, waiting for video"
            case .failed: self.status = "connection failed (network)"
            case .disconnected: self.status = "disconnected"
            default: break
            }
        }
    }

    func peerConnection(_ peerConnection: RTCPeerConnection, didChange stateChanged: RTCSignalingState) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didRemove stream: RTCMediaStream) {}
    func peerConnectionShouldNegotiate(_ peerConnection: RTCPeerConnection) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didChange newState: RTCIceConnectionState) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didChange newState: RTCIceGatheringState) {}
    func peerConnection(_ peerConnection: RTCPeerConnection, didRemove candidates: [RTCIceCandidate]) {}

    // VDO.Ninja's first offer only opens this channel: asked over it for video (not sound), the camera then sends a
    // second offer over it with the video, answered over it too. Also answers its "ping".
    func dataChannelDidChangeState(_ dataChannel: RTCDataChannel) {
        guard dataChannel.readyState == .open else { return }
        sendOver(dataChannel, ["audio": false, "video": true])
        sendOver(dataChannel, ["bitrate": 6000])
    }

    func dataChannel(_ dataChannel: RTCDataChannel, didReceiveMessageWith buffer: RTCDataBuffer) {
        guard let message = (try? JSONSerialization.jsonObject(with: buffer.data)) as? [String: Any] else { return }
        if let ping = message["ping"] { sendOver(dataChannel, ["pong": ping]) }
        queue.async {
            if message["description"] != nil {
                guard let peer = self.peer, let description = self.opened(message, key: "description") as? [String: Any],
                      let sdp = description["sdp"] as? String else { return }
                let type = description["type"] as? String
                if type == "offer" {
                    self.status = "camera found, getting video"
                    peer.setRemoteDescription(RTCSessionDescription(type: .offer, sdp: sdp)) { [weak self] error in
                        guard error == nil else { self?.queue.async { self?.status = "camera's video offer refused" }; return }
                        let wanted = RTCMediaConstraints(mandatoryConstraints: ["OfferToReceiveVideo": "true", "OfferToReceiveAudio": "false"],
                                                         optionalConstraints: nil)
                        peer.answer(for: wanted) { answer, _ in
                            guard let answer = answer else { return }
                            peer.setLocalDescription(answer) { error in
                                guard error == nil else { return }
                                var reply: [String: Any] = ["description": ["type": "answer", "sdp": StreamCamera.preferH264(answer.sdp)]]
                                if let uuid = message["UUID"] { reply["UUID"] = uuid }
                                if let session = message["session"] { reply["session"] = session }
                                self?.sendOver(dataChannel, reply)
                            }
                        }
                    }
                } else if type == "answer" {
                    peer.setRemoteDescription(RTCSessionDescription(type: .answer, sdp: sdp)) { _ in }
                }
            } else if message["candidates"] != nil || message["candidate"] != nil {
                let value = self.opened(message, key: message["candidates"] != nil ? "candidates" : "candidate")
                let list = value as? [[String: Any]] ?? (value as? [String: Any]).map { [$0] } ?? []
                for c in list { self.addCandidate(c) }
            }
        }
    }

    private func sendOver(_ channel: RTCDataChannel, _ message: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: message) else { return }
        channel.sendData(RTCDataBuffer(data: data, isBinary: false))
    }

    // MARK: Frames

    func setSize(_ size: CGSize) {}

    func renderFrame(_ frame: RTCVideoFrame?) {
        guard let frame = frame else { return }
        var elapsed: UInt64 = 0
        let image: CIImage
        if let buffer = frame.buffer as? RTCCVPixelBuffer {
            image = CIImage(cvPixelBuffer: buffer.pixelBuffer)
        } else {
            let start = DispatchTime.now().uptimeNanoseconds
            guard let converted = nv12(frame.buffer.toI420()) else { return }
            elapsed = DispatchTime.now().uptimeNanoseconds - start
            image = CIImage(cvPixelBuffer: converted)
        }
        var picture = image
        switch frame.rotation {
        case ._90: picture = picture.oriented(.right)
        case ._180: picture = picture.oriented(.down)
        case ._270: picture = picture.oriented(.left)
        default: break
        }
        frameLock.lock()
        generation &+= 1
        latest = picture
        if elapsed > 0 {
            convertedFrames += 1
            conversionNs += elapsed
        }
        frames += 1
        frameLock.unlock()
    }

    /// For the stream's stats: what the camera is doing, and the frames it sent since the last time.
    func report(seconds: Double) -> String {
        frameLock.lock()
        let n = frames
        let converted = convertedFrames
        let ns = conversionNs
        convertedFrames = 0
        conversionNs = 0
        frames = 0
        let size = latest?.extent.size
        frameLock.unlock()
        if converted > 0 {
            os_log(.debug, log: broadcastLogger, "Camera I420 conversions %d of %d, mean %llu us",
                   converted, n, ns / UInt64(converted) / 1000)
        }
        var text = queue.sync { status }
        if n > 0 {
            text = String(format: "playing %.1f fps", Double(n) / seconds)
            if let size = size { text += " \(Int(size.width))x\(Int(size.height))" }
        }
        return text
    }

    /// A software-decoded frame (VP8, VP9) copied into the 4:2:0 frames Core Image reads.
    private func nv12(_ i420: RTCI420BufferProtocol) -> CVPixelBuffer? {
        let w = Int(i420.width), h = Int(i420.height)
        guard w > 0, h > 0 else { return nil }
        if nv12Pool == nil || nv12Size != CGSize(width: w, height: h) {
            nv12Pool = nil
            let attributes: [String: Any] = [
                kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                kCVPixelBufferWidthKey as String: w,
                kCVPixelBufferHeightKey as String: h,
                kCVPixelBufferIOSurfacePropertiesKey as String: [String: Any](),
            ]
            CVPixelBufferPoolCreate(kCFAllocatorDefault, nil, attributes as CFDictionary, &nv12Pool)
            nv12Size = CGSize(width: w, height: h)
        }
        var made: CVPixelBuffer?
        guard let pool = nv12Pool, CVPixelBufferPoolCreatePixelBuffer(kCFAllocatorDefault, pool, &made) == kCVReturnSuccess,
              let out = made else { return nil }
        let cw = Int(i420.chromaWidth), ch = Int(i420.chromaHeight)
        guard cw == (w + 1) / 2, ch == (h + 1) / 2,
              CVPixelBufferGetPlaneCount(out) == 2,
              CVPixelBufferGetHeightOfPlane(out, 0) >= h,
              CVPixelBufferGetHeightOfPlane(out, 1) >= ch,
              CVPixelBufferLockBaseAddress(out, []) == kCVReturnSuccess else { return nil }
        defer { CVPixelBufferUnlockBaseAddress(out, []) }
        guard let yBase = CVPixelBufferGetBaseAddressOfPlane(out, 0)?.assumingMemoryBound(to: UInt8.self),
              let uvBase = CVPixelBufferGetBaseAddressOfPlane(out, 1)?.assumingMemoryBound(to: UInt8.self) else { return nil }
        let yStride = CVPixelBufferGetBytesPerRowOfPlane(out, 0), uvStride = CVPixelBufferGetBytesPerRowOfPlane(out, 1)
        let sy = Int(i420.strideY), su = Int(i420.strideU), sv = Int(i420.strideV)
        guard sy >= w, su >= cw, sv >= cw, yStride >= w, uvStride >= 2 * cw else { return nil }
        // Fetch each WebRTC plane once, outside the row loops.
        Self.copyI420(i420.dataY, sy, i420.dataU, su, i420.dataV, sv, yBase, yStride, uvBase, uvStride, w, h)
        return out
    }

    // Also compiled directly by native/test/camera.sh on macOS.
    private static func copyI420(_ y: UnsafePointer<UInt8>, _ sy: Int,
                                 _ u: UnsafePointer<UInt8>, _ su: Int,
                                 _ v: UnsafePointer<UInt8>, _ sv: Int,
                                 _ yBase: UnsafeMutablePointer<UInt8>, _ yStride: Int,
                                 _ uvBase: UnsafeMutablePointer<UInt8>, _ uvStride: Int,
                                 _ w: Int, _ h: Int) {
        if sy == w && yStride == w {
            memcpy(yBase, y, w * h)
        } else {
            for row in 0..<h {
                memcpy(yBase + row * yStride, y + row * sy, w)
            }
        }
        let cw = (w + 1) / 2, ch = (h + 1) / 2
        for row in 0..<ch {
            let line = uvBase + row * uvStride
            let cb = u + row * su, cr = v + row * sv
            for col in 0..<cw {
                line[col * 2] = cb[col]
                line[col * 2 + 1] = cr[col]
            }
        }
    }
}

/// Normalized layout coordinates arrive as pixels measured from the top left.
private func streamBox(_ value: Any?, height: Int) -> CGRect? {
    guard let r = value as? [NSNumber], r.count == 4, r[2].intValue > 0, r[3].intValue > 0 else { return nil }
    return CGRect(x: r[0].intValue, y: height - r[1].intValue - r[3].intValue, width: r[2].intValue, height: r[3].intValue)
}

private func streamLayer(in box: CGRect, draw: (CGContext, CGSize) -> Void) -> CIImage? {
    // Limit temporary allocations on high resolution streams.
    let scale = min(1, 960 / max(box.width, box.height))
    let size = CGSize(width: ceil(box.width * scale), height: ceil(box.height * scale))
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    let image = UIGraphicsImageRenderer(size: size, format: format).image { draw($0.cgContext, size) }
    guard let cg = image.cgImage else { return nil }
    return CIImage(cgImage: cg, options: [.colorSpace: NSNull()]).transformed(by:
        CGAffineTransform(translationX: box.minX, y: box.minY).scaledBy(x: box.width / size.width, y: box.height / size.height))
}

/// Alert audio is mixed into ReplayKit's samples, never played through the phone speaker.
final class StreamAlertSound {
    private let lock = NSLock()
    private let synth: AVSpeechSynthesizer?
    private var pending: [Float] = []
    private var cursor = 0.0
    private static let rate = 24000.0

    init(speech: Bool) {
        synth = speech ? AVSpeechSynthesizer() : nil
    }

    private func enqueueClip(_ file: URL?, gain: Float) {
        var clip: [Float] = []
        guard let file = file, let audio = try? AVAudioFile(forReading: file) else { return }
        let format = audio.processingFormat
        guard format.channelCount <= 2, format.sampleRate <= 192000,
              let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 4096) else { return }
        while clip.count < 120000 {
            do { try audio.read(into: buffer) } catch { break }
            guard buffer.frameLength > 0 else { break }
            let samples = Self.mono(buffer)
            if samples.isEmpty { break }
            clip.append(contentsOf: samples.prefix(120000 - clip.count))
        }
        enqueue(clip, gain: gain)
    }

    private static func mono(_ pcm: AVAudioPCMBuffer) -> [Float] {
        let scale = pcm.format.sampleRate / rate
        guard scale > 0, pcm.frameLength > 0 else { return [] }
        let count = Int(Double(pcm.frameLength) / scale)
        if let data = pcm.floatChannelData {
            return (0..<count).map { data[0][Int(Double($0) * scale) * pcm.stride] }
        }
        if let data = pcm.int16ChannelData {
            return (0..<count).map { Float(data[0][Int(Double($0) * scale) * pcm.stride]) / 32768 }
        }
        return []
    }

    private func enqueue(_ samples: [Float], gain: Float) {
        let scaled = samples.map { $0 * gain }
        lock.lock()
        defer { lock.unlock() }
        // Keep at most 15 seconds, even if the app stops sending audio.
        if cursor >= 1 {
            let consumed = min(Int(cursor), pending.count)
            pending.removeFirst(consumed)
            cursor -= Double(consumed)
        }
        pending.append(contentsOf: scaled.prefix(360000 - pending.count))
    }

    func play(file: URL?, volume: Int, message: String?) {
        let gain = Float(max(0, min(100, volume))) * 327.68
        guard gain > 0 else { return }
        enqueueClip(file, gain: gain)
        guard let synth = synth, let message = message, !message.isEmpty else { return }
        let utterance = AVSpeechUtterance(string: String(message.prefix(160)))
        synth.write(utterance) { [weak self] buffer in
            if let pcm = buffer as? AVAudioPCMBuffer, pcm.frameLength > 0 {
                self?.enqueue(Self.mono(pcm), gain: gain)
            }
        }
    }

    func mix(into samples: UnsafeMutablePointer<Int16>, frames: Int, rate: Double) {
        lock.lock()
        defer { lock.unlock() }
        guard !pending.isEmpty else { return }
        for i in 0..<frames {
            if Int(cursor) >= pending.count {
                pending.removeAll()
                cursor = 0
                break
            }
            let add = pending[Int(cursor)]
            for c in 0..<2 {
                let value = Float(samples[i * 2 + c]) + add
                samples[i * 2 + c] = value.isFinite ? Int16(max(-32768, min(32767, value))) : 0
            }
            cursor += Self.rate / rate
        }
    }
}

/// Pop-ups on the stream for follows, subscribers, members, donations, bits, raids and Super Chats, on Twitch and
/// YouTube, from Streamlabs (its Socket API, with the socket token the person pasted in the app; lib/stream_alerts.dart),
/// and, when the person signed in with Twitch (lib/twitch_sign_in.dart), Twitch's own from Twitch (EventSub over a
/// WebSocket; Streamlabs' Twitch ones are then left out, so none shows twice).
/// Drawn here, into the picture (StreamPicture), so they show wherever the stream goes. The app's "Test alert" button
/// shows a made-up one (the Darwin notification below).
final class StreamAlerts: NSObject {
    static let testNotification = "com.destinovacall.app.streamAlertTest"

    private struct Profile {
        let style: String
        let image, audio: URL?
        let anchor: Int?
        let duration: Double
        let volume: Int
        let speech: Bool
        let color, titleColor, messageColor, background, border: UIColor
    }

    private struct Alert {
        let profile: Profile
        let title: String
        let message: String
    }

    private let token: String
    private let twitch: (token: String, clientId: String, userId: String)?
    private var twitchSocket: URLSessionWebSocketTask?
    private let texts: [String: String]
    private let profiles: [String: Profile]
    private let testFile: URL
    private let frameSize: CGSize
    private let chatName, chatText, chatBackground: UIColor
    private let bounds: CGRect?
    private let chat: CGRect?
    private var source: CGImageSource?
    private var frame = 0
    private var nextFrame = 0.0
    private var cached: CIImage?
    let sound: StreamAlertSound
    private let lock = NSLock()
    private var waiting: [Alert] = []
    private var showing: (alert: Alert, since: Double)?
    private var seen = Set<String>()

    private lazy var session = URLSession(configuration: .default)
    private var socket: URLSessionWebSocketTask?
    private var pinger: DispatchSourceTimer?
    private var stopped = false
    private let queue = DispatchQueue(label: "com.destinovacall.app.broadcast.alerts")

    init?(config: [String: Any], container: URL, width: Int, height: Int) {
        texts = config["texts"] as? [String: String] ?? [:]
        chat = streamBox(config["chat"], height: height)
        bounds = streamBox(config["bounds"], height: height)
        guard !texts.isEmpty || chat != nil else { return nil }
        frameSize = CGSize(width: width, height: height)
        testFile = container.appendingPathComponent("stream_alert_test")
        token = (config["token"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if let t = config["twitch"] as? [String: String], let token = t["token"], let client = t["clientId"], let user = t["userId"] {
            twitch = (token, client, user)
        } else {
            twitch = nil
        }
        func tint(_ values: [String: Any], _ key: String, _ fallback: UInt32, alpha: CGFloat = 1) -> UIColor {
            let rgb = (values[key] as? NSNumber)?.uint32Value ?? fallback
            return UIColor(red: CGFloat((rgb >> 16) & 255) / 255, green: CGFloat((rgb >> 8) & 255) / 255,
                           blue: CGFloat(rgb & 255) / 255, alpha: alpha)
        }
        chatName = tint(config, "chatName", 0xC9F569)
        chatText = tint(config, "chatText", 0xFFFFFF)
        chatBackground = tint(config, "chatBackground", 0x101210, alpha: 0.82)
        let media = container.appendingPathComponent("stream_alerts", isDirectory: true)
        let settings = config["profiles"] as? [String: [String: Any]] ?? [:]
        profiles = settings.mapValues { values in
            Profile(style: values["style"] as? String ?? "Modern",
                    image: (values["image"] as? String).map { media.appendingPathComponent($0) },
                    audio: (values["audio"] as? String).map { media.appendingPathComponent($0) },
                    anchor: values["anchor"] as? Int,
                    duration: max(2, min(30, (values["duration"] as? NSNumber)?.doubleValue ?? 6)),
                    volume: values["volume"] as? Int ?? 70, speech: values["speech"] as? Bool ?? false,
                    color: tint(values, "color", 0xC9F569), titleColor: tint(values, "title", 0xFFFFFF),
                    messageColor: tint(values, "message", 0xE0E2DD),
                    background: tint(values, "background", 0x101210, alpha: 0.92), border: tint(values, "border", 0xC9F569))
        }
        sound = StreamAlertSound(speech: profiles.values.contains { $0.speech })
        super.init()
    }

    func start() {
        let observer = Unmanaged.passUnretained(self).toOpaque()
        CFNotificationCenterAddObserver(
            CFNotificationCenterGetDarwinNotifyCenter(), observer,
            { _, observer, _, _, _ in
                guard let observer = observer else { return }
                Unmanaged<StreamAlerts>.fromOpaque(observer).takeUnretainedValue().test()
            },
            StreamAlerts.testNotification as CFString, nil, .deliverImmediately)
        if !token.isEmpty { queue.async { self.connect() } }
        if twitch != nil { queue.async { self.connectTwitch() } }
    }

    func stop() {
        CFNotificationCenterRemoveObserver(
            CFNotificationCenterGetDarwinNotifyCenter(), Unmanaged.passUnretained(self).toOpaque(),
            CFNotificationName(StreamAlerts.testNotification as CFString), nil)
        queue.sync {
            stopped = true
            pinger?.cancel()
            pinger = nil
            socket?.cancel(with: .goingAway, reason: nil)
            socket = nil
            twitchSocket?.cancel(with: .goingAway, reason: nil)
            twitchSocket = nil
        }
    }

    private func test() {
        let requested = (try? String(contentsOf: testFile, encoding: .utf8)) ?? ""
        guard let key = requested.isEmpty ? (texts["donation"] != nil ? "donation" : texts.keys.sorted().first) : requested,
              let template = texts[key], let profile = profiles[key] else { return }
        let amount = key == "bits" ? "100" : key == "raid" ? "24" : "$5.00"
        add(Alert(profile: profile, title: fill(template, name: "Destinova", amount: amount, months: "3"), message: "This is a test alert"))
    }

    private func add(_ alert: Alert) {
        lock.lock()
        if waiting.count < 20 { waiting.append(alert) }
        lock.unlock()
    }

    // MARK: Streamlabs (socket.io 2, Engine.IO 3, over a WebSocket)

    private func connect() {
        guard !stopped, var parts = URLComponents(string: "wss://sockets.streamlabs.com/socket.io/") else { return }
        parts.queryItems = [
            URLQueryItem(name: "token", value: token),
            URLQueryItem(name: "EIO", value: "3"),
            URLQueryItem(name: "transport", value: "websocket"),
        ]
        guard let url = parts.url else { return }
        let socket = session.webSocketTask(with: url)
        self.socket = socket
        socket.resume()
        receive(socket)
    }

    private func receive(_ socket: URLSessionWebSocketTask) {
        socket.receive { [weak self] result in
            guard let self = self else { return }
            self.queue.async {
                guard socket === self.socket, !self.stopped else { return }
                switch result {
                case .success(.string(let text)):
                    self.handle(text, on: socket)
                    self.receive(socket)
                case .success:
                    self.receive(socket)
                case .failure:
                    self.retry()
                }
            }
        }
    }

    private func retry() {
        pinger?.cancel()
        pinger = nil
        socket?.cancel(with: .goingAway, reason: nil)
        socket = nil
        queue.asyncAfter(deadline: .now() + 5) { [weak self] in self?.connect() }
    }

    private func handle(_ text: String, on socket: URLSessionWebSocketTask) {
        if text.hasPrefix("0") {
            // Opened: the client pings every pingInterval.
            let info = (try? JSONSerialization.jsonObject(with: Data(text.dropFirst().utf8))) as? [String: Any]
            let every = max(5.0, ((info?["pingInterval"] as? NSNumber)?.doubleValue ?? 25000) / 1000)
            let timer = DispatchSource.makeTimerSource(queue: queue)
            timer.schedule(deadline: .now() + every, repeating: every)
            timer.setEventHandler { socket.send(.string("2")) { _ in } }
            timer.resume()
            pinger?.cancel()
            pinger = timer
        } else if text.hasPrefix("42") {
            guard let list = (try? JSONSerialization.jsonObject(with: Data(text.dropFirst(2).utf8))) as? [Any],
                  list.count >= 2, list[0] as? String == "event", let event = list[1] as? [String: Any] else { return }
            received(event)
        } else if text.hasPrefix("41") || text.hasPrefix("1") {
            retry()
        }
    }

    private func received(_ event: [String: Any]) {
        guard let type = event["type"] as? String else { return }
        // Twitch's own come from Twitch when signed in.
        if twitch != nil, type != "donation", event["for"] as? String == "twitch_account" { return }
        let youtube = event["for"] as? String == "youtube_account"
        let key = youtube && (type == "follow" || type == "subscription") ? "youtube_\(type)" : type
        guard let template = texts[key], let profile = profiles[key] else { return }
        let items = event["message"] as? [[String: Any]] ?? []
        for item in items {
            // Streamlabs sometimes sends the same event twice.
            if let id = item["_id"] as? String ?? (item["id"] as? String) {
                if seen.contains(id) { continue }
                seen.insert(id)
            }
            func string(_ keys: [String]) -> String? {
                for k in keys {
                    if let s = item[k] as? String, !s.isEmpty { return s }
                    if let n = item[k] as? NSNumber { return n.stringValue }
                }
                return nil
            }
            let name = string(["name", "from", "display_name"]) ?? "Someone"
            let amount = string(["formatted_amount", "formattedAmount", "displayString", "raiders", "viewers", "amount"]) ?? ""
            let months = string(["months"]) ?? "1"
            let message = string(["message", "comment"]) ?? ""
            add(Alert(profile: profile, title: fill(template, name: name, amount: amount, months: months), message: message))
        }
    }

    // MARK: Twitch (EventSub over a WebSocket, with the sign-in's token)

    private func connectTwitch(to address: String = "wss://eventsub.wss.twitch.tv/ws") {
        guard !stopped, let url = URL(string: address) else { return }
        let socket = session.webSocketTask(with: url)
        twitchSocket = socket
        socket.resume()
        receiveTwitch(socket)
    }

    private func receiveTwitch(_ socket: URLSessionWebSocketTask) {
        socket.receive { [weak self] result in
            guard let self = self else { return }
            self.queue.async {
                guard socket === self.twitchSocket, !self.stopped else { return }
                switch result {
                case .success(.string(let text)):
                    self.handleTwitch(text)
                    self.receiveTwitch(socket)
                case .success:
                    self.receiveTwitch(socket)
                case .failure:
                    self.twitchSocket = nil
                    self.queue.asyncAfter(deadline: .now() + 5) { [weak self] in self?.connectTwitch() }
                }
            }
        }
    }

    private func handleTwitch(_ text: String) {
        guard let message = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any],
              let meta = message["metadata"] as? [String: Any], let kind = meta["message_type"] as? String else { return }
        let payload = message["payload"] as? [String: Any] ?? [:]
        switch kind {
        case "session_welcome":
            if let id = (payload["session"] as? [String: Any])?["id"] as? String { subscribeTwitch(session: id) }
        case "session_reconnect":
            // Twitch moves the connection; the subscriptions go along.
            if let next = (payload["session"] as? [String: Any])?["reconnect_url"] as? String {
                let old = twitchSocket
                connectTwitch(to: next)
                queue.asyncAfter(deadline: .now() + 10) { old?.cancel(with: .goingAway, reason: nil) }
            }
        case "notification":
            guard let type = meta["subscription_type"] as? String, let event = payload["event"] as? [String: Any] else { return }
            if seen.count > 1024 { seen.removeAll(keepingCapacity: true) }
            if let id = meta["message_id"] as? String {
                if seen.contains(id) { return }
                seen.insert(id)
            }
            func s(_ key: String) -> String {
                if let v = event[key] as? String { return v }
                if let n = event[key] as? NSNumber { return n.stringValue }
                return ""
            }
            if type.hasPrefix("channel.chat.") {
                chatEvent(type, event)
                return
            }
            switch type {
            case "channel.follow":
                notify("follow", name: s("user_name"))
            case "channel.subscribe":
                notify("subscription", name: s("user_name"))
            case "channel.subscription.message":
                notify("subscription", name: s("user_name"), months: s("cumulative_months"),
                       message: (event["message"] as? [String: Any])?["text"] as? String ?? "")
            case "channel.cheer":
                notify("bits", name: (event["is_anonymous"] as? Bool ?? false) ? "Anonymous" : s("user_name"), amount: s("bits"),
                       message: s("message"))
            case "channel.raid":
                notify("raid", name: s("from_broadcaster_user_name"), amount: s("viewers"))
            default:
                break
            }
        default:
            break
        }
    }

    private func subscribeTwitch(session id: String) {
        guard let twitch = twitch, let url = URL(string: "https://api.twitch.tv/helix/eventsub/subscriptions") else { return }
        let me = twitch.userId
        var wanted: [(String, String, [String: String])] = texts.isEmpty ? [] : [
            ("channel.follow", "2", ["broadcaster_user_id": me, "moderator_user_id": me]),
            ("channel.subscribe", "1", ["broadcaster_user_id": me]),
            ("channel.subscription.message", "1", ["broadcaster_user_id": me]),
            ("channel.cheer", "1", ["broadcaster_user_id": me]),
            ("channel.raid", "1", ["to_broadcaster_user_id": me]),
        ]
        if chat != nil {
            for type in ["channel.chat.message", "channel.chat.clear", "channel.chat.clear_user_messages", "channel.chat.message_delete"] {
                wanted.append((type, "1", ["broadcaster_user_id": me, "user_id": me]))
            }
        }
        for (type, version, condition) in wanted {
            var request = URLRequest(url: url)
            request.httpMethod = "POST"
            request.setValue("Bearer \(twitch.token)", forHTTPHeaderField: "Authorization")
            request.setValue(twitch.clientId, forHTTPHeaderField: "Client-Id")
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = try? JSONSerialization.data(withJSONObject: [
                "type": type, "version": version, "condition": condition,
                "transport": ["method": "websocket", "session_id": id],
            ])
            session.dataTask(with: request).resume()
        }
    }

    private func notify(_ key: String, name: String, amount: String = "", months: String = "1", message: String = "") {
        guard let template = texts[key], let profile = profiles[key] else { return }
        add(Alert(profile: profile, title: fill(template, name: name.isEmpty ? "Someone" : name, amount: amount, months: months), message: message))
    }

    private func fill(_ template: String, name: String, amount: String, months: String) -> String {
        template.replacingOccurrences(of: "{name}", with: name)
            .replacingOccurrences(of: "{amount}", with: amount)
            .replacingOccurrences(of: "{months}", with: months)
    }

    // MARK: Drawing

    private var lines: [(id: String, user: String, text: String)] = []
    private var chatDirty = false
    private var chatImage: CIImage?
    private var lastChat = -1.0

    private func chatEvent(_ type: String, _ event: [String: Any]) {
        guard chat != nil else { return }
        lock.lock()
        defer { lock.unlock() }
        switch type {
        case "channel.chat.message":
            guard let name = event["chatter_user_name"] as? String,
                  let message = event["message"] as? [String: Any], let text = message["text"] as? String else { return }
            if lines.count >= 6 { lines.removeFirst() }
            lines.append((event["message_id"] as? String ?? "", event["chatter_user_id"] as? String ?? "",
                          "\(name)   \(String(text.prefix(150)))"))
        case "channel.chat.message_delete":
            lines.removeAll { $0.id == event["message_id"] as? String }
        case "channel.chat.clear_user_messages":
            lines.removeAll { $0.user == event["target_user_id"] as? String }
        case "channel.chat.clear":
            lines.removeAll()
        default: return
        }
        chatDirty = true
    }

    func chatLayer(at time: Double) -> CIImage? {
        guard let box = chat else { return nil }
        guard time - lastChat > 0.15 else { return chatImage }
        lock.lock()
        guard chatDirty else { lock.unlock(); return chatImage }
        let messages = lines
        chatDirty = false
        lock.unlock()
        lastChat = time
        chatImage = messages.isEmpty ? nil : streamLayer(in: box) { ctx, size in
            let unit = size.height / 420
            var y = size.height
            for line in messages.reversed() {
                let text = NSMutableAttributedString(string: line.text, attributes: [
                    .foregroundColor: self.chatText, .font: UIFont.systemFont(ofSize: 24 * unit, weight: .semibold),
                ])
                if let split = line.text.range(of: "   ") {
                    text.addAttribute(.foregroundColor, value: self.chatName,
                                      range: NSRange(line.text.startIndex..<split.lowerBound, in: line.text))
                }
                let width = size.width - 30 * unit
                let h = min(62 * unit, ceil(text.boundingRect(with: CGSize(width: width, height: 62 * unit),
                    options: [.usesLineFragmentOrigin], context: nil).height))
                y -= h + 22 * unit
                if y < 0 { break }
                self.chatBackground.setFill()
                UIBezierPath(roundedRect: CGRect(x: 0, y: y, width: size.width, height: h + 22 * unit),
                             cornerRadius: 16 * unit).fill()
                text.draw(with: CGRect(x: 15 * unit, y: y + 11 * unit, width: width, height: h),
                          options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine], context: nil)
                y -= 6 * unit
            }
        }
        return chatImage
    }

    /// Keep a single decoded thumbnail. GIFs reuse the card until the next frame is due.
    private func artwork(_ index: Int) -> UIImage? {
        guard let source = source else { return nil }
        let options: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
                                       kCGImageSourceThumbnailMaxPixelSize: 300, kCGImageSourceShouldCache: false]
        return CGImageSourceCreateThumbnailAtIndex(source, index, options as CFDictionary).map { UIImage(cgImage: $0) }
    }

    func layer(at time: Double) -> CIImage? {
        guard var box = bounds else { return nil }
        if let current = showing, time - current.since >= current.alert.profile.duration {
            showing = nil
            source = nil
            cached = nil
        }
        if showing == nil {
            lock.lock()
            let next = waiting.isEmpty ? nil : waiting.removeFirst()
            lock.unlock()
            guard let alert = next else { return nil }
            showing = (alert, time)
            frame = 0
            nextFrame = 0
            cached = nil
            let profile = alert.profile
            source = profile.image.flatMap { CGImageSourceCreateWithURL($0 as CFURL, nil) }
            queue.async {
                self.sound.play(file: profile.audio, volume: profile.volume, message: profile.speech ? alert.message : nil)
            }
        }
        guard let current = showing else { return nil }
        let t = time - current.since
        if cached == nil || t >= nextFrame {
            if let index = current.alert.profile.anchor, (0..<9).contains(index) {
                func offset(_ length: CGFloat, _ extent: CGFloat, _ step: Int) -> CGFloat {
                    let free = max(0, length - extent)
                    let margin = min(length * 0.05, free / 2)
                    return [margin, free / 2, free - margin][step]
                }
                box.origin.x = offset(frameSize.width, box.width, index % 3)
                box.origin.y = offset(frameSize.height, box.height, 2 - index / 3)
            }
            cached = draw(current.alert, box: box, picture: artwork(frame))
            nextFrame = .infinity
            if let source = source, CGImageSourceGetCount(source) > 1 {
                let props = CGImageSourceCopyPropertiesAtIndex(source, frame, nil) as? [CFString: Any]
                let gif = props?[kCGImagePropertyGIFDictionary] as? [CFString: Any]
                let delay = gif?[kCGImagePropertyGIFDelayTime] as? Double ?? 0.1
                nextFrame = t + max(0.066, delay)
                frame = (frame + 1) % CGImageSourceGetCount(source)
            }
        }
        guard var image = cached else { return nil }
        let shown = CGFloat(max(0, min(1, t / 0.35, (current.alert.profile.duration - t) / 0.35)))
        if shown < 1 {
            image = image.transformed(by: CGAffineTransform(translationX: 0, y: (shown - 1) * box.height * 0.12))
            image = image.applyingFilter("CIColorMatrix", parameters: [
                "inputRVector": CIVector(x: shown, y: 0, z: 0, w: 0),
                "inputGVector": CIVector(x: 0, y: shown, z: 0, w: 0),
                "inputBVector": CIVector(x: 0, y: 0, z: shown, w: 0),
                "inputAVector": CIVector(x: 0, y: 0, z: 0, w: shown),
            ])
        }
        return image
    }

    private func draw(_ alert: Alert, box: CGRect, picture: UIImage?) -> CIImage? {
        let style = alert.profile.style
        let classic = style == "Classic", neon = style == "Neon", minimal = style == "Minimal"
        return streamLayer(in: box) { ctx, size in
            let u = size.height / 300
            let art = (classic ? 142 : 90) * u
            let pad = 28 * u
            let width = size.width - (classic ? 2 * pad : 3 * pad + art)
            let paragraph = NSMutableParagraphStyle()
            paragraph.alignment = classic ? .center : .natural
            let title = NSAttributedString(string: String(alert.title.prefix(160)), attributes: [
                .font: UIFont.systemFont(ofSize: (classic ? 36 : 43) * u, weight: .heavy),
                .foregroundColor: alert.profile.titleColor, .paragraphStyle: paragraph,
            ])
            let message = NSAttributedString(string: String(alert.message.prefix(200)), attributes: [
                .font: UIFont.systemFont(ofSize: 30 * u, weight: .medium),
                .foregroundColor: alert.profile.messageColor, .paragraphStyle: paragraph,
            ])
            let options: NSStringDrawingOptions = [.usesLineFragmentOrigin, .truncatesLastVisibleLine]
            func height(_ text: NSAttributedString, _ limit: CGFloat) -> CGFloat {
                let bound = CGSize(width: width, height: limit * u)
                return min(bound.height, ceil(text.boundingRect(with: bound, options: options, context: nil).height))
            }
            let th = height(title, classic ? 90 : 108)
            let mh = minimal || alert.message.isEmpty ? 0 : height(message, classic ? 40 : 76)
            let total = th + (mh > 0 ? 6 * u + mh : 0)
            let h = max(art, total) + 2 * pad
            let y = (size.height - h) / 2
            if classic {
                ctx.setShadow(offset: .zero, blur: 6 * u, color: UIColor.black.cgColor)
            } else {
                let card = CGRect(x: 8 * u, y: y, width: size.width - 16 * u, height: h)
                let path = UIBezierPath(roundedRect: card, cornerRadius: minimal ? h / 2 : 36 * u)
                alert.profile.background.setFill()
                path.fill()
                if neon {
                    ctx.saveGState()
                    ctx.setShadow(offset: .zero, blur: 14 * u, color: alert.profile.border.cgColor)
                    alert.profile.border.setStroke()
                    path.lineWidth = 5 * u
                    path.stroke()
                    ctx.restoreGState()
                }
            }
            let r = CGRect(x: classic ? (size.width - art) / 2 : pad,
                           y: classic ? 0 : (size.height - art) / 2, width: art, height: art)
            if let image = picture ?? UIImage(systemName: "heart.fill")?.withTintColor(alert.profile.color, renderingMode: .alwaysOriginal) {
                let fit = art / max(1, max(image.size.width, image.size.height))
                let w = image.size.width * fit, h = image.size.height * fit
                image.draw(in: CGRect(x: r.midX - w / 2, y: r.midY - h / 2, width: w, height: h))
            }
            let x = classic ? pad : art + 2 * pad
            let top = classic ? art + 10 * u : (size.height - total) / 2
            title.draw(with: CGRect(x: x, y: top, width: width, height: th), options: options, context: nil)
            if mh > 0 {
                message.draw(with: CGRect(x: x, y: top + th + 6 * u, width: width, height: mh), options: options, context: nil)
            }
        }
    }
}

enum VoiceRing {
    static let rate = 48000.0
    static let ring = 48000

    static func swapStereo(_ samples: UnsafeMutablePointer<Int16>, frames: Int) {
        for i in 0..<(frames * 2) { samples[i] = samples[i].byteSwapped }
    }

    /// How far behind what's written a ring is read: 80 ms at first, at most 300 ms (StreamVoice reads further
    /// behind once packets have come late), and how far past that the reader may fall before it skips ahead.
    static let cushion = 3840.0
    static let mostCushion = 14400.0
    static let slack = 9600.0

    /// The curve through four neighbouring samples, between the two in the middle (as hermite in
    /// native/broadcast/audio.rs).
    static func hermite(_ y0: Float, _ y1: Float, _ y2: Float, _ y3: Float, _ f: Float) -> Float {
        let c1 = 0.5 * (y2 - y0)
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2)
        return ((c3 * f + c2) * f + c1) * f + y1
    }

    /// The next samples of a ring written at 48 kHz, read [cushion] samples behind what's written (the same as
    /// broadcast_mix in native/broadcast/audio.rs). A negative [readAt] means waiting for the cushion to fill, at
    /// position -readAt - 1: at the start, and after the ring ran dry. Reading at the ring's very edge left a short
    /// hole in the voice on every packet, which made it sound robotic.
    static func read(_ out: inout [Float], written: UInt64, readAt: inout Double, step: Double, cushion: Double,
                     _ at: (Int) -> Float) {
        let end = Double(written)
        var waiting = readAt < 0
        var t = waiting ? -readAt - 1 : readAt
        if t > end || end - t > cushion + slack {
            t = max(0, end - cushion)
            waiting = true
        }
        if waiting && end - t >= cushion { waiting = false }
        let size = UInt64(ring)
        for i in 0..<out.count {
            if waiting || t + 2 >= end {
                // A short read must never repeat voice from the previous callback.
                waiting = true
                out[i] = 0
                continue
            }
            let k = UInt64(t), f = Float(t - Double(k))
            out[i] = hermite(at(Int((k + size - 1) % size)), at(Int(k % size)),
                             at(Int((k + 1) % size)), at(Int((k + 2) % size)), f)
            t += step
        }
        readAt = waiting ? -t - 1 : t
    }
}

/// Your voice on a stream to Twitch or YouTube, mixed into the phone's sound.
///  * In a voice room: the call's own microphone after its clean-up, which the app writes into `stream_voice` in the
///    shared app group (StreamVoiceWriter in app/ios/Runner/MicCleanup.m; the same layout as AppSound's file). So it
///    sounds as it does in the call, and muted there is muted on the stream.
///  * Out of voice: the microphone iOS hands this extension, when it was turned on in the Start Broadcast sheet.
final class StreamVoice {
    private static let rate = 48000.0
    private static let ring = 48000

    private let wanted: Bool
    private let lock = NSLock()
    // The call's voice (the app writes it).
    private var map: UnsafeMutableRawPointer?
    private var callSeen: UInt64 = 0
    private var callSeenAt = 0.0
    private var callReadAt = -1.0
    // The extension's own microphone.
    private var mic: [Float] = []
    private var micWritten: UInt64 = 0
    private var micReadAt = -1.0
    // Its packets are one stream: the fraction of a sample and the last three samples carried to the next packet
    // (starting each packet afresh put a small jump in the voice 43 times a second).
    private var micRate = 0.0
    private var micPhase = 0.0
    private var micHistory = [Float](repeating: 0, count: 3)
    // How far behind each ring's end it is read, and when it last ran dry (see settle).
    private var callCushion = VoiceRing.cushion
    private var micCushion = VoiceRing.cushion
    private var callDryAt = 0.0
    private var micDryAt = 0.0
    // For the stream's report.
    private var source = "none"
    private var soundRate = 0.0
    private var late = 0
    // The volumes set in the app (0 to 2; stream_levels.json, read every two seconds while streaming).
    private var voiceGain: Float = 1
    private var soundGain: Float = 1

    func setLevels(voice: Float, sound: Float) {
        lock.lock()
        voiceGain = max(0, min(2, voice))
        soundGain = max(0, min(2, sound))
        lock.unlock()
    }
    // Noise removal on the extension's microphone (out of voice): RNNoise on each 10 ms, collected here first.
    private var pending = 0
    #if canImport(DestinovaStreamDenoise)
    private var denoise: OpaquePointer?
    #endif

    /// [clean]: noise removal on the extension's own microphone (the call's is already cleaned).
    init(path: String, wanted: Bool, clean: Bool) {
        self.wanted = wanted
        guard wanted else { return }
        #if canImport(DestinovaStreamDenoise)
        if clean {
            // One pass, as the app's own clean-up: two made the voice sound robotic.
            denoise = stream_denoise_create(1)
        }
        #endif
        let size = MemoryLayout<UInt64>.size + StreamVoice.ring * MemoryLayout<Float>.size
        let fd = open(path, O_RDWR | O_CREAT, 0o644)
        guard fd >= 0 else { return }
        defer { close(fd) }
        var info = stat()
        if fstat(fd, &info) == 0, Int(info.st_size) < size { ftruncate(fd, off_t(size)) }
        if let m = mmap(nil, size, PROT_READ, MAP_SHARED, fd, 0), m != UnsafeMutableRawPointer(bitPattern: -1) {
            map = m
            callSeen = m.load(as: UInt64.self)
        }
    }

    deinit {
        if let map = map { munmap(map, MemoryLayout<UInt64>.size + StreamVoice.ring * MemoryLayout<Float>.size) }
        #if canImport(DestinovaStreamDenoise)
        if let denoise = denoise { stream_denoise_free(denoise) }
        #endif
    }

    // Fill the ring directly. With RNNoise, publish only complete, cleaned
    // 10 ms blocks. The 48000-sample ring holds exactly 100 such blocks.
    private func appendMic(_ fill: (UnsafeMutablePointer<Float>, Int) -> Int) {
        lock.lock()
        defer { lock.unlock() }
        if mic.isEmpty { mic = [Float](repeating: 0, count: StreamVoice.ring) }
        mic.withUnsafeMutableBufferPointer { samples in
            while true {
                let start = Int(micWritten % UInt64(StreamVoice.ring))
                let target = samples.baseAddress! + start
                #if canImport(DestinovaStreamDenoise)
                if let denoise = denoise {
                    pending += fill(target + pending, 480 - pending)
                    if pending < 480 { break }
                    stream_denoise_process(denoise, target, 480)
                    micWritten += 480
                    pending = 0
                    continue
                }
                #endif
                let room = StreamVoice.ring - start
                let count = fill(target, room)
                micWritten += UInt64(count)
                if count < room { break }
            }
        }
    }

    /// Sound as 16-bit values held as floats, one array per channel (at most two).
    private static func samples(_ sampleBuffer: CMSampleBuffer) -> (channels: [[Float]], rate: Double)? {
        guard let description = CMSampleBufferGetFormatDescription(sampleBuffer),
              let format = CMAudioFormatDescriptionGetStreamBasicDescription(description)?.pointee,
              format.mFormatID == kAudioFormatLinearPCM, format.mSampleRate > 0 else { return nil }
        let frames = CMSampleBufferGetNumSamples(sampleBuffer)
        guard frames > 0 else { return nil }
        let isFloat = format.mFormatFlags & kAudioFormatFlagIsFloat != 0
        let bigEndian = format.mFormatFlags & kAudioFormatFlagIsBigEndian != 0
        let separate = format.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0
        let channels = max(1, Int(format.mChannelsPerFrame))
        let bits = Int(format.mBitsPerChannel)
        guard (isFloat && bits == 32) || (!isFloat && bits == 16) else { return nil }
        let kept = min(2, channels)
        var out = [[Float]](repeating: [Float](repeating: 0, count: frames), count: kept)
        do {
            try sampleBuffer.withAudioBufferList { list, _ in
                func sample(_ buffer: AudioBuffer, _ index: Int) -> Float {
                    guard let data = buffer.mData else { return 0 }
                    if isFloat {
                        guard (index + 1) * 4 <= Int(buffer.mDataByteSize) else { return 0 }
                        var raw = data.loadUnaligned(fromByteOffset: index * 4, as: UInt32.self)
                        if bigEndian { raw = raw.byteSwapped }
                        return Float(bitPattern: raw) * 32768
                    }
                    guard (index + 1) * 2 <= Int(buffer.mDataByteSize) else { return 0 }
                    var raw = data.loadUnaligned(fromByteOffset: index * 2, as: UInt16.self)
                    if bigEndian { raw = raw.byteSwapped }
                    return Float(Int16(bitPattern: raw))
                }
                for c in 0..<kept {
                    if separate {
                        guard c < list.count else { break }
                        let buffer = list[c]
                        for i in 0..<frames { out[c][i] = sample(buffer, i) }
                    } else {
                        guard let first = list.first else { break }
                        for i in 0..<frames { out[c][i] = sample(first, i * channels + c) }
                    }
                }
            }
        } catch {
            return nil
        }
        return (out, format.mSampleRate)
    }

    /// A microphone packet at [rate]: where the one before left off, or a fresh start when the rate changed.
    private func micStart(_ rate: Double) -> Double {
        lock.lock()
        defer { lock.unlock() }
        if rate != micRate {
            micRate = rate
            micPhase = 0
            micHistory = [0, 0, 0]
        }
        return micPhase
    }

    /// The extension's own microphone: kept at 48 kHz, mono.
    func microphone(_ sampleBuffer: CMSampleBuffer) {
        guard wanted else { return }
        #if canImport(DestinovaBroadcastAudio)
        if withBroadcastPCM(sampleBuffer, { pcm, rate in
            var t = micStart(rate)
            let step = rate / StreamVoice.rate
            appendMic { broadcast_mic(&pcm, $0, $1, &t, step, micHistory) }
            micPhase = max(0, t - Double(pcm.frames))
            broadcast_mic_done(&pcm, &micHistory)
        }) { return }
        #endif
        guard let got = StreamVoice.samples(sampleBuffer), let first = got.channels.first else { return }
        let second = got.channels.count > 1 ? got.channels[1] : first
        var t = micStart(got.rate)
        let step = got.rate / StreamVoice.rate
        let history = micHistory
        func at(_ k: Int) -> Float { k < 0 ? history[3 + k] : (first[k] + second[k]) * 0.5 }
        appendMic { output, room in
            var count = 0
            while count < room && t < Double(first.count) {
                let i = Int(t), f = Float(t - Double(i))
                output[count] = VoiceRing.hermite(at(i - 3), at(i - 2), at(i - 1), at(i), f)
                count += 1
                t += step
            }
            return count
        }
        micPhase = max(0, t - Double(first.count))
        for i in max(0, first.count - 3)..<first.count { micHistory = [micHistory[1], micHistory[2], at(i)] }
    }

    /// After a read. A ring that ran dry and was being read again within half a second had only come late (it wasn't
    /// stopped or muted): from then on it is read further behind, so the same delay leaves no hole next time.
    private func settle(before: Double, after: Double, dryAt: inout Double, cushion: inout Double, now: Double) {
        if before >= 0 && after < 0 {
            dryAt = now
        } else if before < 0 && after >= 0 && now - dryAt < 0.5 {
            late += 1
            cushion = min(VoiceRing.mostCushion, cushion * 1.5)
        }
    }

    /// For the stream's report: where the voice comes from, the rates and how often it came late.
    func report() -> String {
        lock.lock()
        defer { lock.unlock() }
        guard wanted else { return "voice off" }
        let behind = Int(((source == "call" ? callCushion : micCushion) / StreamVoice.rate * 1000).rounded())
        let from = source == "call" ? "the call" : source == "mic" ? "the microphone at \(Int(micRate)) Hz" : "nowhere yet"
        return "voice from \(from), sound at \(Int(soundRate)) Hz, read \(behind) ms behind, late \(late) times"
    }

    // Select the cleaned call when it has published samples within the last
    // three seconds. Keep the chosen ring and its cursor under the same lock.
    // [use] gets the ring, how much is written, where it's read (to move on), how far behind to read, and the volumes.
    private func withVoice(rate: Double, _ use: (UnsafePointer<Float>?, UInt64, inout Double, Double, Float, Float) -> Void) {
        lock.lock()
        defer { lock.unlock() }
        soundRate = rate
        let now = ProcessInfo.processInfo.systemUptime
        if wanted, let map = map {
            let written = map.load(as: UInt64.self)
            if written != callSeen {
                callSeen = written
                callSeenAt = now
            }
            if callSeenAt > 0, now - callSeenAt < 3 {
                let ring = (map + MemoryLayout<UInt64>.size).assumingMemoryBound(to: Float.self)
                let before = callReadAt
                use(UnsafePointer(ring), written, &callReadAt, callCushion, soundGain, voiceGain)
                settle(before: before, after: callReadAt, dryAt: &callDryAt, cushion: &callCushion, now: now)
                source = "call"
                return
            }
        }
        if wanted && micWritten > 0 {
            let before = micReadAt
            mic.withUnsafeBufferPointer { use($0.baseAddress, micWritten, &micReadAt, micCushion, soundGain, voiceGain) }
            settle(before: before, after: micReadAt, dryAt: &micDryAt, cushion: &micCushion, now: now)
            source = "mic"
        } else {
            var unused = -1.0
            use(nil, 0, &unused, VoiceRing.cushion, soundGain, voiceGain)
        }
    }

    /// The phone's sound in [sampleBuffer] with your voice added, as a new buffer for the same moment (16-bit stereo
    /// at the same rate); nil when it can't be read (the caller then sends it as it is).
    func mixed(into sampleBuffer: CMSampleBuffer, alert: StreamAlertSound?) -> CMSampleBuffer? {
        let time = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
        #if canImport(DestinovaBroadcastAudio)
        var result: CMSampleBuffer?
        if withBroadcastPCM(sampleBuffer, { pcm, rate in
            result = StreamVoice.buffer(frames: pcm.frames, rate: rate, at: time) { output in
                withVoice(rate: rate) { ring, written, cursor, cushion, sound, voice in
                    cursor = broadcast_mix(&pcm, output, ring, written, cursor, StreamVoice.rate / rate, sound, voice,
                                           cushion)
                }
                alert?.mix(into: output, frames: pcm.frames, rate: rate)
            }
        }) { return result }
        #endif
        guard let got = StreamVoice.samples(sampleBuffer), let left = got.channels.first else { return nil }
        let right = got.channels.count > 1 ? got.channels[1] : left
        let frames = left.count
        var voice = [Float](repeating: 0, count: frames)
        var soundGain: Float = 1, voiceGain: Float = 1
        withVoice(rate: got.rate) { ring, written, cursor, cushion, sound, gain in
            soundGain = sound
            voiceGain = gain
            if let ring = ring {
                VoiceRing.read(&voice, written: written, readAt: &cursor, step: StreamVoice.rate / got.rate,
                               cushion: cushion) { ring[$0] }
            }
        }
        return StreamVoice.buffer(frames: frames, rate: got.rate, at: time) { mix in
            for i in 0..<frames {
                let l = left[i] * soundGain + voice[i] * voiceGain, r = right[i] * soundGain + voice[i] * voiceGain
                mix[i * 2] = l.isFinite ? Int16(max(-32768, min(32767, l))) : 0
                mix[i * 2 + 1] = r.isFinite ? Int16(max(-32768, min(32767, r))) : 0
            }
            alert?.mix(into: mix, frames: frames, rate: got.rate)
        }
    }

    private static func buffer(frames: Int, rate: Double, at time: CMTime,
                               fill: (UnsafeMutablePointer<Int16>) -> Void) -> CMSampleBuffer? {
        var description = AudioStreamBasicDescription(
            mSampleRate: rate, mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked,
            mBytesPerPacket: 4, mFramesPerPacket: 1, mBytesPerFrame: 4, mChannelsPerFrame: 2, mBitsPerChannel: 16,
            mReserved: 0)
        var format: CMAudioFormatDescription?
        guard CMAudioFormatDescriptionCreate(
            allocator: kCFAllocatorDefault, asbd: &description, layoutSize: 0, layout: nil, magicCookieSize: 0,
            magicCookie: nil, extensions: nil, formatDescriptionOut: &format) == noErr, let format = format else { return nil }
        let bytes = frames * 4
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(
            allocator: kCFAllocatorDefault, memoryBlock: nil, blockLength: bytes, blockAllocator: kCFAllocatorDefault,
            customBlockSource: nil, offsetToData: 0, dataLength: bytes, flags: kCMBlockBufferAssureMemoryNowFlag,
            blockBufferOut: &block) == kCMBlockBufferNoErr, let block = block else { return nil }
        // A newly allocated block normally has one contiguous segment. Fill
        // it in place, retaining a copy path for fragmented backing storage.
        var data: UnsafeMutablePointer<Int8>?
        var contiguous = 0
        if CMBlockBufferGetDataPointer(block, atOffset: 0, lengthAtOffsetOut: &contiguous,
                                       totalLengthOut: nil, dataPointerOut: &data) == kCMBlockBufferNoErr,
           let data = data, contiguous >= bytes, Int(bitPattern: data) % MemoryLayout<Int16>.alignment == 0 {
            fill(UnsafeMutableRawPointer(data).assumingMemoryBound(to: Int16.self))
        } else {
            var samples = [Int16](repeating: 0, count: frames * 2)
            samples.withUnsafeMutableBufferPointer { fill($0.baseAddress!) }
            let copied = samples.withUnsafeBytes { raw in
                CMBlockBufferReplaceDataBytes(with: raw.baseAddress!, blockBuffer: block,
                                              offsetIntoDestination: 0, dataLength: bytes)
            }
            guard copied == kCMBlockBufferNoErr else { return nil }
        }
        var made: CMSampleBuffer?
        guard CMAudioSampleBufferCreateReadyWithPacketDescriptions(
            allocator: kCFAllocatorDefault, dataBuffer: block, formatDescription: format, sampleCount: frames,
            presentationTimeStamp: time, packetDescriptions: nil, sampleBufferOut: &made) == noErr else { return nil }
        return made
    }
}
#else
/// Without HaishinKit (a build whose Pods leave it out) there is no streaming to Twitch or YouTube: never armed, so every
/// broadcast is a screen shared in a call.
final class StreamOut {
    var onEnd: ((String) -> Void)?

    static func armed(in container: URL) -> StreamOut? { nil }

    func start() {}

    func stop() {}

    func append(_ sampleBuffer: CMSampleBuffer, type: RPSampleBufferType) {}
}
#endif
