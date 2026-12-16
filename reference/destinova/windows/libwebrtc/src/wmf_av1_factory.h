// Destinova: adds AV1 on the graphics card (see wmf_av1_encoder.h) in front of another encoder factory.

#ifndef LIB_WEBRTC_WIN_WMF_AV1_FACTORY_H_
#define LIB_WEBRTC_WIN_WMF_AV1_FACTORY_H_

#include <memory>

#include "api/video_codecs/video_encoder_factory.h"

namespace webrtc {

// AV1 is encoded on the graphics card when this computer has a hardware AV1 encoder, with `builtin`'s encoder
// (libaom, on the processor) taking over if the hardware one can't start or fails while encoding. Everything else,
// and AV1 on a computer without such an encoder, goes to `builtin`.
std::unique_ptr<VideoEncoderFactory> CreateWmfAv1EncoderFactory(
    std::unique_ptr<VideoEncoderFactory> builtin);

}  // namespace webrtc

#endif  // LIB_WEBRTC_WIN_WMF_AV1_FACTORY_H_
