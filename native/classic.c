// The same single-translation-unit classic RNNoise as Destinova.
#include "../reference/destinova/audio/rnnoise_all.c"
#include "noise.h"
#include <stdint.h>
#include <stdlib.h>

void *cs_strong_open(const uint8_t *weights, size_t length);
void cs_strong_close(void *state);
void cs_strong_frame(void *state, float *pcm);

typedef struct {
    DenoiseState *classic;
    void *strong;
} Filter;

void *cs_noise_create(const uint8_t *model, size_t size) {
    if ((model && size != CS_MODEL_BYTES) || (!model && size)) return NULL;
    Filter *filter = (Filter *)calloc(1, sizeof(*filter));
    if (!filter) return NULL;
    if (model) filter->strong = cs_strong_open(model, size);
    else filter->classic = rnnoise_create(NULL);
    if (!filter->strong && !filter->classic) {
        free(filter);
        return NULL;
    }
    return filter;
}
void cs_noise_free(void *instance) {
    Filter *filter = (Filter *)instance;
    if (!filter) return;
    if (filter->strong) cs_strong_close(filter->strong);
    if (filter->classic) rnnoise_destroy(filter->classic);
    free(filter);
}
void cs_noise_process(void *instance, int16_t *samples, int stride) {
    Filter *filter = (Filter *)instance;
    float pcm[480];
    if (!filter || !samples || (stride != 1 && stride != 2)) return;
    for (int i = 0; i < 480; ++i) pcm[i] = samples[i * stride];
    if (filter->strong) cs_strong_frame(filter->strong, pcm);
    else rnnoise_process_frame(filter->classic, pcm, pcm);
    for (int i = 0; i < 480; ++i) {
        float s = pcm[i];
        samples[i * stride] = (int16_t)(s > 32767 ? 32767 : s < -32768 ? -32768 : s);
    }
}
