// RNNoise for your voice on a stream to Twitch or YouTube from the iPhone when you're not in a voice room: the
// screen extension's own microphone (StreamVoice in ios/Broadcast/SampleHandler.swift) has none of the app's clean-up.
// In a voice room the stream takes the call's microphone, already cleaned (ios/Runner/MicCleanup.m).
// Built into the extension as the DestinovaStreamDenoise pod (DestinovaStreamDenoise.podspec, test builds only for
// now, like the streaming). DeepFilterNet isn't used here: iOS closes the extension past about 50 MB.
#ifndef DESTINOVA_STREAM_DENOISE_H
#define DESTINOVA_STREAM_DENOISE_H

#ifdef __cplusplus
extern "C" {
#endif

typedef struct StreamDenoise StreamDenoise;

/// strength: 1 light (one pass), 2 normal and 3 strong (two passes), as in mic_denoise.h.
StreamDenoise *stream_denoise_create(int strength);
void stream_denoise_free(StreamDenoise *d);

/// Cleans 10 ms of 48 kHz mono sound (480 samples, 16-bit values held as floats) in place.
void stream_denoise_process(StreamDenoise *d, float *samples, int count);

#ifdef __cplusplus
}
#endif

#endif
