"""Local changes for the Broadcast target's pinned HaishinKit 1.9.9 pod."""
from pathlib import Path
import sys

sources = Path(sys.argv[1]) / "Sources"


def edit(file, before, after):
    path = sources / (file + ".swift")
    text = path.read_text()
    if after in text:
        return
    if text.count(before) != 1:
        raise RuntimeError(f"Review Destinova patch for {file} before upgrading HaishinKit")
    path.chmod(path.stat().st_mode | 0o200)
    path.write_text(text.replace(before, after))


# stream.frameRate only sets the capture rate and RTMP metadata in this release.
edit("Codec/VideoCodecSettings", "public var frameInterval: Double = 0.0",
     "public var frameInterval: Double = 0.0\n    public var broadcastFPS: Int?")
edit("Codec/VideoCodecSettings",
     "(codec.expectedFrameRate <= 30) ? codec.expectedFrameRate : 0",
     "broadcastFPS.map { Double($0) } ?? codec.expectedFrameRate")
edit("Codec/VideoCodecSettings", "return !(videoSize == rhs.videoSize &&",
     "return !(broadcastFPS == rhs.broadcastFPS && videoSize == rhs.videoSize &&")

# Optional preference, separate from required properties so unsupported devices can still stream.
edit("Codec/VTSessionMode", "status = session.prepareToEncodeFrames()", """if #available(iOS 14.0, *), videoCodec.settings.broadcastFPS == 60,
               videoCodec.settings.format == .hevc {
                let result = VTSessionSetProperty(session,
                    key: kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality, value: kCFBooleanFalse)
                BroadcastMeter.shared.preference(result == noErr)
            }
            status = session.prepareToEncodeFrames()""")

# Upgrade cached pods too. Do not add a second counter when running pod install again.
queue = "public var broadcastQueueBytes: Int64 { socket?.queueBytesOut.value ?? 0 }"
edit("RTMP/RTMPConnection", "public var totalBytesOut: Int64 {",
     queue + "\n    public var totalBytesOut: Int64 {")
edit("RTMP/RTMPConnection", queue,
     """public func disconnectStalledBroadcast(threshold: Int64) {
        (socket as? RTMPNWSocket)?.recoverBroadcast(threshold: threshold)
    }
    """ + queue)
edit("RTMP/RTMPNWSocket", "func close(isDisconnected: Bool) {",
     """func recoverBroadcast(threshold: Int64) {
        networkQueue.async { [weak self] in
            guard let self, self.connected, self.queueBytesOut.value >= threshold else { return }
            self.close(isDisconnected: true)
        }
    }

    func close(isDisconnected: Bool) {""")
mux = "BroadcastMeter.shared.mux(keyframe: keyframe, time: decodeTimeStamp.seconds"
previous = next((line.strip() for line in (sources / "RTMP/RTMPMuxer.swift").read_text().splitlines()
                 if line.strip().startswith(mux)), None)
hook = mux + ", bytes: data.count, pts: sampleBuffer.presentationTimeStamp.seconds)"
if previous:
    edit("RTMP/RTMPMuxer", previous, hook)
else:
    edit("RTMP/RTMPMuxer", "stream.frameCount += 1", "stream.frameCount += 1\n            " + hook)
edit("Codec/VideoCodec", "_ = session?.encodeFrame(",
     """guard let encoder = session else { return }
        let meter = BroadcastMeter.shared
        meter.submit()
        let result = encoder.encodeFrame(""")
edit("Codec/VideoCodec", "guard let sampleBuffer, status == noErr else {",
     """meter.finish(success: status == noErr && sampleBuffer != nil)
            guard let sampleBuffer, status == noErr else {""")
edit("Codec/VideoCodec", """delegate?.videoCodec(self, didOutput: sampleBuffer)
        }
    }

    func append(_ sampleBuffer""",
     """delegate?.videoCodec(self, didOutput: sampleBuffer)
        }
        if result != noErr { meter.finish(success: false) }
    }

    func append(_ sampleBuffer""")

# Include the meter in an existing compilation unit, including on repeated pod installs.
path = sources / "Codec/VideoCodec.swift"
marker = "\n// Destinova broadcast diagnostics\n"
updated = path.read_text().split(marker)[0] + marker + Path(__file__).with_name("Meter.swift").read_text()
if updated != path.read_text():
    path.chmod(path.stat().st_mode | 0o200)
    path.write_text(updated)

# Enhanced RTMP composition time is signed PTS minus DTS for the same frame.
# Using the previous frame's DTS leaks capture jitter into display timing and
# can overflow Int32 on the first frame when ReplayKit uses system uptime.
edit("RTMP/RTMPTimestamp", """let compositionTime = (sampleBuffer.presentationTimeStamp + kRTMPTimestamp_compositiionTimeOffset).seconds - updatedAt
        return Int32(compositionTime * 1000)""",
     """let delta = sampleBuffer.presentationTimeStamp.seconds - sampleBuffer.decodeTimeStamp.seconds
        guard delta.isFinite else { return 0 }
        return Int32(max(-8388608.0, min(8388607.0, (delta * 1000).rounded())))""")

# Compare the actual media clocks at the muxer, after audio resampling and encoding.
edit("RTMP/RTMPMuxer", "let timedelta = try audioTimestamp.update(when)",
     """let timedelta = try audioTimestamp.update(when)
            if when.isHostTimeValid { BroadcastMeter.shared.audio(when.seconds) }""")

# Feed the optional local comparison writer the compressed samples accepted by the muxer.
if "if !stream.externalVideo {" not in (sources / "RTMP/RTMPMuxer.swift").read_text():
    edit("RTMP/RTMPMuxer", "stream.frameCount += 1", """stream.frameCount += 1
            BroadcastMeter.shared.copyVideo(sampleBuffer, keyframe: keyframe)""")

# Force a clean random access point on the first frame after a capture interruption.
edit("Extension/VTCompressionSession+Extension", "frameProperties: nil,",
     """frameProperties: BroadcastMeter.shared.forceKeyframe(at: presentationTimeStamp.seconds)
                ? [kVTEncodeFrameOptionKey_ForceKeyFrame as String: true] as CFDictionary : nil,""")

# Reuse the pinned pod's header builder, without materialising header+payload
# only to split it back apart. Keep split() for non-NW transports and the
# extended timestamp case, whose continuation offsets differ from header size.
chunk = sources / "RTMP/RTMPChunk.swift"
text = chunk.read_text()
if "func prepareBroadcastHeader(" not in text:
    # Upgrade cached copies of the previous packet builder too.
    if "    func broadcastPacket(" in text:
        start = text.index("    func broadcastPacket(")
        text = text[:start] + text[text.index("    func split(", start):]
    start = text.index("            guard _data.isEmpty else {")
    body = text.index("            _data.append(type.toBasicHeader(streamId))", start)
    end = text.index("            var data = Data()", body)
    header = "\n".join(line[4:] for line in text[body:end].rstrip().splitlines())
    text = text[:start] + "            prepareBroadcastHeader(message)\n" + text[end:]
    methods = """    private func prepareBroadcastHeader(_ message: RTMPMessage) {
        guard _data.isEmpty else { return }
""" + header + """
    }

    func broadcastPacket(_ size: Int) -> Data {
        guard let message else { return _data }
        if message.timestamp >= RTMPChunk.maxTimestamp || type == .two || type == .three {
            return split(size).reduce(into: Data()) { $0.append($1) }
        }
        prepareBroadcastHeader(message)
        let payload = message.payload
        message.length = _data.count + payload.count
        return broadcastChunks(header: _data, payload: payload, size: size,
                               continuation: payload.count > size ? RTMPChunkType.three.toBasicHeader(streamId) : Data())
    }

"""
    insert = text.index("    func split(")
    chunk.chmod(chunk.stat().st_mode | 0o200)
    chunk.write_text(text[:insert] + methods + text[insert:])
socket = sources / "RTMP/RTMPNWSocket.swift"
send = "doOutput(data: chunk.broadcastPacket(chunkSizeS))"
if send not in socket.read_text():
    # Also handle cached pods with the earlier split-and-join patch.
    text = socket.read_text()
    start = text.index("let chunks: [Data] = chunk.split(chunkSizeS)")
    end = text.index("if logger.isEnabledFor(level: .trace)", start)
    edit("RTMP/RTMPNWSocket", text[start:end], send + "\n        ")

# Standalone capture uses the same VideoToolbox session and no network session.
# Only the video codec is needed. The recorder takes mixed PCM from ReplayKit.
edit("RTMP/RTMPStream", "private weak var connection: RTMPConnection?", """private weak var connection: RTMPConnection?
    public private(set) var localCapture = false
    public func startLocalCapture() {
        localCapture = true
        mixer.videoIO.startRunning()
    }
    public func stopLocalCapture() {
        mixer.videoIO.stopRunning()
    }""")
edit("RTMP/RTMPMuxer", "func append(_ sampleBuffer: CMSampleBuffer) {",
     """func append(_ sampleBuffer: CMSampleBuffer) {
        if stream?.localCapture == true {
            BroadcastMeter.shared.copyVideo(sampleBuffer, keyframe: !sampleBuffer.isNotSync)
            return
        }""")

# The vertical encoder is shared by the replay writer and YouTube. Feed its
# compressed H.264 frames straight to the second muxer, starting at an IDR.
edit("RTMP/RTMPStream", "public var fcPublishName: String?", """public var fcPublishName: String?
    public var externalVideo = false

    public func appendEncodedVideo(_ sample: CMSampleBuffer) {
        lockQueue.async { [weak self] in
            guard let self, self.externalVideo, case .publishing = self.readyState,
                  self.muxer.isRunning.value else { return }
            if self.muxer.videoFormat == nil {
                guard !sample.isNotSync, let format = sample.formatDescription else { return }
                self.muxer.videoFormat = format
            }
            self.muxer.append(sample)
        }
    }""")
edit("RTMP/RTMPStream", "if !videoInputFormats.isEmpty {", "if externalVideo || !videoInputFormats.isEmpty {")
# Keep the global primary-stream tap and timing counters isolated.
edit("RTMP/RTMPMuxer", """stream.frameCount += 1
            BroadcastMeter.shared.copyVideo(sampleBuffer, keyframe: keyframe)
            """ + hook, """stream.frameCount += 1
            if !stream.externalVideo {
                BroadcastMeter.shared.copyVideo(sampleBuffer, keyframe: keyframe)
                """ + hook + """
            }""")
