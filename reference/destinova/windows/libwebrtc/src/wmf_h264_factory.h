// Destinova: adds H.264 on the graphics card (see wmf_h264_encoder.h) in front of another encoder factory.

#ifndef LIB_WEBRTC_WIN_WMF_H264_FACTORY_H_
#define LIB_WEBRTC_WIN_WMF_H264_FACTORY_H_

#include <memory>

#include "api/video_codecs/video_decoder_factory.h"
#include "api/video_codecs/video_encoder_factory.h"

namespace webrtc {

// H.264 (packetization mode 1, what LiveKit uses) is encoded on the graphics card when this computer has a hardware
// H.264 encoder, with `builtin`'s encoder (OpenH264, on the processor) as the fallback for each stream: if the
// hardware encoder can't start or fails while encoding. Everything else goes to `builtin`.
std::unique_ptr<VideoEncoderFactory> CreateWmfH264EncoderFactory(
    std::unique_ptr<VideoEncoderFactory> builtin);

// H.264 is decoded on the graphics card with Windows' decoder (wmf_h265_decoder.h, made for both), so watching a
// shared screen doesn't load the processor; `builtin`'s decoder (FFmpeg, on the processor) takes over for a stream
// whenever that one can't (WebRTC's software fallback wrapper). Everything else goes to `builtin`.
std::unique_ptr<VideoDecoderFactory> CreateWmfH264DecoderFactory(
    std::unique_ptr<VideoDecoderFactory> builtin);

}  // namespace webrtc

#endif  // LIB_WEBRTC_WIN_WMF_H264_FACTORY_H_
