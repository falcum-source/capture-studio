// See stream_denoise.h.
#include "stream_denoise.h"

#include <stdlib.h>

#include "mic_denoise.h"

struct StreamDenoise {
  MicDenoise d;
};

StreamDenoise *stream_denoise_create(int strength) {
  StreamDenoise *s = calloc(1, sizeof(StreamDenoise));
  if (s == NULL) return NULL;
  mic_denoise_init(&s->d);
  mic_denoise_set(&s->d, strength);
  return s;
}

void stream_denoise_free(StreamDenoise *s) {
  if (s == NULL) return;
  mic_denoise_free(&s->d);
  free(s);
}

void stream_denoise_process(StreamDenoise *s, float *samples, int count) {
  if (s == NULL || samples == NULL || count != MIC_DENOISE_FRAME) return;
  mic_denoise_process(&s->d, samples, count);
}
