# RNNoise for the voice on a stream from the iPhone (stream_denoise.h), built into the screen extension (ios/Podfile's
# Broadcast target).
Pod::Spec.new do |s|
  s.name = 'DestinovaStreamDenoise'
  s.version = '0.1.0'
  s.summary = 'RNNoise noise removal for the voice on streams'
  s.homepage = 'https://github.com/xiph/rnnoise'
  s.license = { :type => 'BSD' }
  s.author = 'Destinova'
  s.source = { :path => '.' }
  s.platform = :ios, '15.0'
  s.source_files = 'stream_denoise.h', 'stream_denoise.c', 'stream_rnnoise.c'
  s.public_header_files = 'stream_denoise.h'
  s.preserve_paths = 'mic_denoise.h', 'rnnoise2_all.c', 'rnnoise/**/*', 'rnnoise2/**/*'
  s.pod_target_xcconfig = { 'GCC_OPTIMIZATION_LEVEL' => '3', 'GCC_WARN_INHIBIT_ALL_WARNINGS' => 'YES' }
end
