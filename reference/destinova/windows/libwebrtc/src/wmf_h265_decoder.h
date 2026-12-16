// Destinova: H.265 decoding through Windows Media Foundation, in place of the library's wmf_h265_decoder (made
// from webrtc-sdk/libwebrtc's, BSD-3-Clause). Shared screens from the Windows app come in H.265, and the library's
// decoder showed them black:
// - it took the first HEVC decoder Windows listed, hardware ones first, and drove it the synchronous way; hardware
//   decoders are asynchronous and refuse that;
// - it never gave the decoder the graphics card, and read the picture with the wrong size (H.265 decoders pad it,
//   e.g. 1080 to 1088 rows) and stride.
// This one uses the synchronous decoder (Microsoft's, from the HEVC Video Extensions), lets it decode on the graphics
// card (DXVA) where it can and on the processor where not, and asks for a new key frame whenever it loses its place.
// When it can't start or keeps failing there, it moves on: graphics card, then processor, then FFmpeg's decoder; its
// name (ImplementationName) says what went wrong on the way.
// Same class and functions as the library's, so wmf_h265_factory.cc uses it unchanged.

#ifndef LIB_WEBRTC_WIN_WMF_H265_DECODER_H_
#define LIB_WEBRTC_WIN_WMF_H265_DECODER_H_

#include <d3d11.h>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mftransform.h>
#include <wrl/client.h>

#include <cstdint>
#include <deque>
#include <memory>
#include <string>
#include <vector>

#include "src/win/wmf_video_io.h"
#include "api/video/encoded_image.h"
#include "common_video/include/video_frame_buffer_pool.h"
#include "api/video/video_frame.h"
#include "api/video_codecs/video_codec.h"
#include "api/video_codecs/video_decoder.h"

namespace webrtc {

class WmfH265Decoder : public VideoDecoder {
 public:
  // h264: Windows' H.264 decoder on the graphics card instead (wrapped in WebRTC's software fallback, see
  // wmf_h264_factory.cc): it hands over to WebRTC's own decoder whenever it can't.
  // av1: the same with Windows' AV1 decoder (the AV1 Video Extension), WebRTC's own being dav1d on the processor.
  explicit WmfH265Decoder(bool h264 = false, bool av1 = false);
  ~WmfH265Decoder() override;

  static std::unique_ptr<WmfH265Decoder> Create();
  // Whether this computer has a decoder that takes H.265 (checked once): Windows' or FFmpeg's.
  static bool IsSupported();
  // Whether Windows has an H.264 decoder (checked once).
  static bool IsH264Supported();
  // Whether Windows has an AV1 decoder (checked once): the AV1 Video Extension from the Microsoft Store.
  static bool IsAv1Supported();

  bool Configure(const Settings& settings) override;
  int32_t Decode(const EncodedImage& input_image, bool missing_frames,
                 int64_t render_time_ms) override;
  int32_t RegisterDecodeCompleteCallback(
      DecodedImageCallback* callback) override;
  int32_t Release() override;
  DecoderInfo GetDecoderInfo() const override;
  const char* ImplementationName() const override;

 private:
  struct Pending {
    int64_t sample_time;
    uint32_t rtp_timestamp;
    int64_t ntp_time_ms;
  };

  const GUID& Subtype() const;
  const char* Name() const;  // for the log
  HRESULT Start(bool use_gpu);
  // FFmpeg's decoder (its DLLs next to the app), when Windows has none.
  HRESULT StartFfmpeg();
  int32_t DecodeFfmpeg(const EncodedImage& input_image);
  void Stop();
  HRESULT SetUpGpu();
  // With the picture's size when it's known (0: without).
  HRESULT SetInputType(UINT32 width, UINT32 height);
  HRESULT SetOutputType();
  HRESULT Feed(const uint8_t* data, size_t size, int64_t sample_time, bool key);
  // Takes out one decoded picture and hands it on. MF_E_TRANSFORM_NEED_MORE_INPUT when there is none.
  HRESULT Drain();
  bool DeliverPicture(IMFSample* sample);
  // Only recycle pictures once WebRTC and every renderer have released them.
  VideoFrameBufferPool pictures_{false, 6};
  scoped_refptr<I420Buffer> Picture(int width, int height);
  // Logs, flushes and asks for a key frame; after a few failures on the graphics card, the processor from then on,
  // and after a few there (H.265), FFmpeg's decoder.
  int32_t Fail(HRESULT hr, const char* where);

  // Wrapped in WebRTC's software fallback (H.264 and AV1): only on the graphics card, handing over when it can't.
  const bool h264_;
  const bool av1_;
  DecodedImageCallback* callback_ = nullptr;
  bool com_initialized_ = false;
  bool mf_started_ = false;
  bool started_ = false;
  bool gpu_ = false;           // the decoder has the graphics card
  bool gpu_failed_ = false;    // it didn't work there: on the processor from now on
  bool windows_failed_ = false;  // Windows' H.265 decoder didn't work at all: FFmpeg's from now on
  bool output_set_ = false;    // the decoder has its output type (it may only offer one once it has seen the stream)
  // The picture's size, from the newest key frame (for the input type).
  UINT32 hint_width_ = 0;
  UINT32 hint_height_ = 0;
  // What went wrong, for the name (ImplementationName): why it isn't on the graphics card, why Windows' decoder isn't
  // used, why FFmpeg's isn't running, and the last frame that failed.
  std::string gpu_trouble_;
  std::string windows_trouble_;
  std::string ffmpeg_trouble_;
  std::string last_failure_;
  mutable std::string name_;
  bool need_key_frame_ = true;
  int errors_ = 0;
  int frames_without_picture_ = 0;
  int64_t next_sample_time_ = 0;
  std::deque<Pending> pending_;

  // The picture as the decoder gives it: the padded size it's stored in, and the part to show.
  UINT32 coded_width_ = 0;
  UINT32 coded_height_ = 0;
  UINT32 visible_width_ = 0;
  UINT32 visible_height_ = 0;
  LONG default_stride_ = 0;
  bool provides_samples_ = false;
  DWORD output_size_ = 0;
  WmfOutputBuffer output_buffer_;

  Microsoft::WRL::ComPtr<IMFTransform> decoder_;
  Microsoft::WRL::ComPtr<ID3D11Device> device_;
  Microsoft::WRL::ComPtr<ID3D11DeviceContext> context_;
  Microsoft::WRL::ComPtr<ID3D11Texture2D> staging_;  // a decoded picture, copied where the processor can read it
  Microsoft::WRL::ComPtr<IMFDXGIDeviceManager> device_manager_;
  UINT reset_token_ = 0;
  DWORD input_stream_id_ = 0;
  DWORD output_stream_id_ = 0;

  // FFmpeg (AVCodecContext, AVPacket, AVFrame), when software_.
  bool software_ = false;
  void* ff_context_ = nullptr;
  void* ff_packet_ = nullptr;
  void* ff_frame_ = nullptr;
  std::vector<uint8_t> ff_input_;
};

}  // namespace webrtc

#endif  // LIB_WEBRTC_WIN_WMF_H265_DECODER_H_
