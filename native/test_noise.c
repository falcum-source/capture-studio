// Desktop smoke test. Supply the verified download and a temporary output path
// to exercise the strong model as well as the built-in classic filter.
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include "noise.h"

static void test(const uint8_t *data, size_t size) {
    void *state = cs_noise_create(data, size);
    assert(state);
    int changed = 0, heard = 0;
    for (int j = 0; j < 80; j++) {
        int16_t stereo[960];
        for (int i = 0; i < 480; i++) {
            stereo[2*i] = (i%24)*300 - 3300;
            stereo[2*i+1] = -999;
        }
        cs_noise_process(state, stereo, 2);
        for (int i = 0; i < 480; i++) {
            assert(stereo[2*i+1] == -999);
            changed += stereo[2*i] != (i%24)*300-3300;
            heard += stereo[2*i] != 0;
        }
    }
    assert(changed && heard);
    cs_noise_free(state);
}
int main(int argc, char **argv) {
    test(NULL, 0);
    puts("Classic passed");
    if (argc == 3) {
        assert(cs_pack_model(argv[1], argv[2]));
        uint8_t *data = malloc(CS_MODEL_BYTES);
        FILE *f = fopen(argv[2], "rb");
        assert(f && data && fread(data, CS_MODEL_BYTES, 1, f) == 1);
        fclose(f);
        test(data, CS_MODEL_BYTES);
        free(data);
        puts("Strong passed");
    }
    return 0;
}
