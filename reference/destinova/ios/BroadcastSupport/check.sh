#!/bin/sh
# Run with a clean HaishinKit.swift 1.9.9 checkout as the first argument.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp -R "$1/Sources" "$work/"
python3 patch.py "$work"
python3 patch.py "$work"
swiftc -frontend -parse ../Broadcast/SampleHandler.swift ../Broadcast/ReplayBuffer.swift ../Runner/AppDelegate.swift ../Runner/ReplayExport.swift ../CallActivity/*.swift "$work/Sources/Extension/VTCompressionSession+Extension.swift" "$work"/Sources/Codec/*.swift "$work"/Sources/RTMP/*.swift
{
  echo 'import Foundation'
  echo 'struct Stamp { var seconds: Double; var isValid = true }'
  echo 'public struct CMSampleBuffer { let presentationTimeStamp, decodeTimeStamp: Stamp }'
  sed -n '/^func verticalRetryDeadline(/,/^}/p; /^final class VerticalDemand {/,/^}/p; /^enum VoiceRing {/,/^}/p; /^struct VerticalProfile {/,/^}/p; /^struct BroadcastCadence {/,/^}/p; /^struct BroadcastBacklog {/,/^}/p; /^struct ScreenMotion {/,/^}/p; /^func compactBroadcast(/,/^}/p' ../Broadcast/SampleHandler.swift
  sed -n '/^final class ReplayArchive {/,/^}/p; /^struct ReplayAudioQueue</,/^}/p; /^struct ReplayWindow {/,/^}/p' ../Broadcast/ReplayBuffer.swift
  # Use the actual placement and sharing logic with stand-ins for Apple GPU and WebRTC objects.
  echo 'struct CGAffineTransform { let translationX, y: CGFloat }'
  echo 'struct CIContext {}'
  echo 'struct CIImage { var origin = CGPoint.zero; func transformed(by offset: CGAffineTransform) -> Self { Self(origin: CGPoint(x: offset.translationX, y: offset.y)) } }'
  echo 'final class StreamCamera { init(view: String, password: String) {} }'
  echo 'final class CameraResize { init(size: CGSize) {}; func layer(source: StreamCamera, context: CIContext) -> CIImage? { CIImage() } }'
  sed -n '/^final class CameraInset {/,/^}/p' ../Broadcast/SampleHandler.swift
  cat Meter.swift
  echo 'extension Stamp: Equatable {}'
  sed -n '/    func getCompositionTime/,/^    }/p' "$work/Sources/RTMP/RTMPTimestamp.swift"
  # Compile the actual outbound chunk serializer with just the message fields it reads.
  cat "$work/Sources/Extension/ExpressibleByIntegerLiteral+Extension.swift"
  echo 'final class RTMPMessage { enum Kind: UInt8 { case video = 9 }; var type = Kind.video; var timestamp: UInt32 = 0; var streamId: UInt32 = 1; var length = 0; var payload = Data() }'
  chunk="$work/Sources/RTMP/RTMPChunk.swift"
  sed '/^        set {/,$d' "$chunk"
  echo '    }'
  sed -n '/^    private(set) var message:/,/^    init(message:/p' "$chunk" | sed '$d'
  sed -n '/^    private func prepareBroadcastHeader/,/^}/p' "$chunk"
  cat Tests.swift
} > "$work/main.swift"
swiftc -module-cache-path "$work/cache" "$work/main.swift" -o "$work/check"
"$work/check"
