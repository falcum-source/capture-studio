// Convert only the numeric tables of a digest-verified upstream model to
// RNNoise weight records. The download is never compiled, linked or executed.
// Keep just int8 weights for quantized layers, as in DISABLE_DEBUG_FLOAT.
#include "noise.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <ctype.h>
#include <math.h>
#include "rnnoise2/nnet.h"

static int pack(FILE *input, FILE *out) {
    char line[1024], type[16], name[44];
    int total = 0, count = 0;
    if (sizeof(WeightHead) != WEIGHT_BLOCK_SIZE ||
        fseek(input, 0, SEEK_END) || ftell(input) != CS_DOWNLOAD_BYTES ||
        fseek(input, 0, SEEK_SET)) return 0;
    while (fgets(line, sizeof(line), input)) {
        if (strncmp(line, "static const ", 13) != 0) continue;
        if (sscanf(line, "static const %15s %43[a-z0-9_][%d] = {", type, name, &count) != 3 ||
            count < 1 || count > 147456) return 0;
        if ((!strncmp(name, "conv2", 5) || !strncmp(name, "gru", 3)) &&
            strstr(name, "_weights_float")) continue;
        WeightHead header = {{'D','N','N','w'}, WEIGHT_BLOB_VERSION, 0, 0, 0, {0}};
        if (!strcmp(type, "opus_int8")) header.type = WEIGHT_TYPE_int8;
        else if (!strcmp(type, "int")) header.type = WEIGHT_TYPE_int;
        else if (strcmp(type, "float")) return 0;
        memcpy(header.name, name, strlen(name));
        const int unit = header.type == WEIGHT_TYPE_int8 ? 1 : 4;
        header.size = count * unit;
        header.block_size = (header.size + 63) & ~63;
        total += WEIGHT_BLOCK_SIZE + header.block_size;
        if (total > CS_MODEL_BYTES || fwrite(&header, sizeof(header), 1, out) != 1) return 0;
        int n = 0;
        while (n < count && fgets(line, sizeof(line), input)) {
            char *p = line;
            while (*p) {
                if (*p == ',' || isspace((unsigned char)*p)) {++p;continue;}
                if (n >= count) return 0;
                char *next;
                if (header.type == WEIGHT_TYPE_float) {
                    const float v = (float)strtod(p, &next);
                    if (next == p || !isfinite(v) || fwrite(&v, 4, 1, out) != 1) return 0;
                } else {
                    const long v = strtol(p, &next, 10);
                    if (next == p || v < -128 || v > (unit == 1 ? 127 : 1000000)) return 0;
                    const int32_t value = (int32_t)v;
                    if (fwrite(&value, unit, 1, out) != 1) return 0;
                }
                n++;
                p = next;
            }
        }
        if (n != count) return 0;
        for (int i = header.size; i < header.block_size; ++i) {
            if (fputc(0, out) == EOF) return 0;
        }
    }
    return total == CS_MODEL_BYTES && !ferror(input) && !ferror(out);
}
int cs_pack_model(const CSPathChar *input, const CSPathChar *output) {
#ifdef _WIN32
    FILE *src = _wfopen(input, L"rb");
    FILE *dst = src ? _wfopen(output, L"wb") : NULL;
#else
    FILE *src = fopen(input, "rb");
    FILE *dst = src ? fopen(output, "wb") : NULL;
#endif
    int ok = src && dst && pack(src, dst);
    if (src) fclose(src);
    if (dst && fclose(dst)) ok = 0;
    return ok;
}
