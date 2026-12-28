// RNNoise 0.2 (2025 "little" model). Build only the evaluator. Namespace the
// symbols shared with the classic version before including upstream files.
#define compute_rnn cs2_compute_rnn
#define rnnoise_create cs2_rnnoise_create
#define rnnoise_destroy cs2_rnnoise_destroy
#define rnnoise_get_frame_size cs2_rnnoise_get_frame_size
#define rnnoise_get_size cs2_rnnoise_get_size
#define rnnoise_init cs2_rnnoise_init
#define rnnoise_process_frame cs2_rnnoise_process_frame
#define USE_WEIGHTS_FILE 1
#define _USE_MATH_DEFINES
#include <math.h>
#ifndef M_PI
#define M_PI 3.14159265358979323846
#endif

#if defined(__clang__)
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wnull-dereference"
#pragma clang diagnostic ignored "-Wshorten-64-to-32"
#pragma clang diagnostic ignored "-Wconversion"
#pragma clang diagnostic ignored "-Wcomma"
#pragma clang diagnostic ignored "-Wunused-function"
#endif

#include "rnnoise2/denoise.c"
#include "rnnoise2/rnn.c"
#include "rnnoise2/pitch.c"
#include "rnnoise2/kiss_fft.c"
#include "rnnoise2/celt_lpc.c"
#include "rnnoise2/nnet.c"
#include "rnnoise2/nnet_default.c"
#include "rnnoise2/parse_lpcnet_weights.c"
#include "rnnoise2/rnnoise_tables.c"
#include "strong_layers.h"

#if defined(__clang__)
#pragma clang diagnostic pop
#endif

#include "noise.h"
typedef struct {
    DenoiseState state;
    uint8_t weights[CS_MODEL_BYTES];
} Strong;

void *cs_strong_open(const uint8_t *weights, size_t length) {
    if (!weights || length != CS_MODEL_BYTES) return NULL;
    Strong *st = (Strong *)malloc(sizeof(Strong));
    if (!st) return NULL;
    memcpy(st->weights, weights, length);
    RNNModel model = {st->weights, NULL, CS_MODEL_BYTES, NULL};
    if (rnnoise_init(&st->state, &model) != 0) {
        free(st);
        return NULL;
    }
    return st;
}
void cs_strong_close(void *state) {
    free(state);
}
void cs_strong_frame(void *state, float *pcm) {
    rnnoise_process_frame(&((Strong *)state)->state, pcm, pcm);
}
