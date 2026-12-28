# Microphone and device sound filters

The small filter uses the BSD-licensed classic RNNoise from `reference/destinova/audio`. The updated filter is the RNNoise 0.2 evaluator from [voice-app](https://github.com/falcum-source/voice-app/tree/3a8d4fce2530f11f5389e0c82935fe792c4e2e6d/app/native/rnnoise2). See both COPYING files. The evaluator is compiled without the optional weights. `strong_layers.h` contains the layer configuration from the matching generated file.

When Strong noise cancelling is first enabled, the platform downloads the [pinned numeric tables](https://raw.githubusercontent.com/falcum-source/voice-app/3a8d4fce2530f11f5389e0c82935fe792c4e2e6d/app/native/rnnoise2/rnnoise_data_little.c) into temporary storage. Only the numbers are read. The app neither compiles nor executes the downloaded text. It checks SHA-256 and length before parsing, discards duplicate debug arrays and verifies the resulting binary. It retains only the weights for inference in app-private storage.

| Data | Bytes | SHA-256 |
| --- | ---: | --- |
| Download | 30,121,147 | eea1aa6fd8726d161876508a6f7d79022bf6ec82508660b4c1ac27c4f9b76c04 |
| Installed | 1,553,664 | 69fbd33c10d90e294673427f71fc4a592398d847efb2db19c99484f88b9343e4 |

For a local smoke test from this directory, compile with `cc -O2 -I rnnoise2 classic.c strong.c pack.c test_noise.c -lm -o /tmp/test-noise`. Run `/tmp/test-noise` for classic or supply two arguments, the verified download path and a new temporary output path, to test both. The test checks that the left channel changes and the right stays untouched.
