#ifndef CAPTURE_STUDIO_NOISE_H
#define CAPTURE_STUDIO_NOISE_H
#include <stdint.h>
#include <stddef.h>

#define CS_DOWNLOAD_BYTES 30121147
#define CS_MODEL_BYTES 1553664

#ifdef _WIN32
typedef wchar_t CSPathChar;
#else
typedef char CSPathChar;
#endif

// The caller authenticates the pinned download first, and verifies the packed
// model's digest before each use. Never parse untrusted weights.
int cs_pack_model(const CSPathChar *input, const CSPathChar *output);
// Pass NULL and zero for classic. A strong instance owns a copy of the weights.
void *cs_noise_create(const uint8_t *model, size_t size);
void cs_noise_free(void *instance);
// Exactly 10 ms of 48 kHz PCM. Stride 2 processes one interleaved stereo side.
void cs_noise_process(void *instance, int16_t *samples, int stride);
#endif
