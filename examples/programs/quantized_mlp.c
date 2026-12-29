#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

enum {
    INPUT_COUNT = 70,
    HIDDEN_COUNT = 16,
    OUTPUT_COUNT = 10,
    INPUT_PADDED = 96,
    HIDDEN_PADDED = 32,
};

static uint16_t f32_to_f16(float value) {
    uint32_t bits;
    memcpy(&bits, &value, sizeof(bits));
    const uint32_t sign = (bits >> 16) & 0x8000;
    const uint32_t mantissa = bits & 0x7FFFFF;
    int32_t exponent = (int32_t)((bits >> 23) & 0xFF) - 127 + 15;

    if (exponent <= 0) {
        if (exponent < -10) {
            return (uint16_t)sign;
        }
        const uint32_t significand = mantissa | 0x800000;
        const unsigned shift = (unsigned)(14 - exponent);
        uint32_t rounded = significand >> shift;
        const uint32_t remainder = significand & ((1u << shift) - 1);
        const uint32_t halfway = 1u << (shift - 1);
        if (remainder > halfway || (remainder == halfway && (rounded & 1))) {
            ++rounded;
        }
        return (uint16_t)(sign | rounded);
    }
    if (exponent >= 31) {
        return (uint16_t)(sign | 0x7C00);
    }

    uint32_t rounded = mantissa >> 13;
    const uint32_t remainder = mantissa & 0x1FFF;
    if (remainder > 0x1000 || (remainder == 0x1000 && (rounded & 1))) {
        ++rounded;
        if (rounded == 0x400) {
            rounded = 0;
            ++exponent;
            if (exponent >= 31) {
                return (uint16_t)(sign | 0x7C00);
            }
        }
    }
    return (uint16_t)(sign | ((uint32_t)exponent << 10) | rounded);
}

static void hash_byte(uint64_t *hash, uint8_t byte) {
    *hash ^= byte;
    *hash *= UINT64_C(1099511628211);
}

static void hash_u32_le(uint64_t *hash, uint32_t value) {
    for (unsigned shift = 0; shift < 32; shift += 8) {
        hash_byte(hash, (uint8_t)(value >> shift));
    }
}

static void hash_u16_le(uint64_t *hash, uint16_t value) {
    hash_byte(hash, (uint8_t)value);
    hash_byte(hash, (uint8_t)(value >> 8));
}

static int8_t signed_value(unsigned value) {
    return (int8_t)((int)(value % 255) - 127);
}

int main(void) {
    int8_t input[INPUT_COUNT];
    int8_t weights1[HIDDEN_COUNT][INPUT_PADDED] = {{0}};
    int32_t bias1[HIDDEN_COUNT];
    int8_t hidden[HIDDEN_COUNT];
    int8_t weights2[OUTPUT_COUNT][HIDDEN_PADDED] = {{0}};
    int32_t bias2[OUTPUT_COUNT];
    int32_t accumulators[OUTPUT_COUNT];
    uint16_t scores[OUTPUT_COUNT];

    for (unsigned i = 0; i < INPUT_COUNT; ++i) {
        input[i] = signed_value(37 * i + 11);
    }
    for (unsigned j = 0; j < HIDDEN_COUNT; ++j) {
        bias1[j] = (int32_t)((19 * j + 5) % 31) - 15;
        for (unsigned i = 0; i < INPUT_COUNT; ++i) {
            weights1[j][i] = signed_value(17 * i + 29 * j + 3);
        }
    }
    for (unsigned j = 0; j < OUTPUT_COUNT; ++j) {
        bias2[j] = (int32_t)((19 * j + 5) % 31) - 15;
        for (unsigned i = 0; i < HIDDEN_COUNT; ++i) {
            weights2[j][i] = signed_value(13 * i + 31 * j + 7);
        }
    }

    for (unsigned j = 0; j < HIDDEN_COUNT; ++j) {
        int32_t sum = bias1[j];
        for (unsigned i = 0; i < INPUT_COUNT; ++i) {
            sum += (int32_t)input[i] * (int32_t)weights1[j][i];
        }
        int32_t quantized = sum >> 7;
        if (quantized < 0) {
            quantized = 0;
        } else if (quantized > 127) {
            quantized = 127;
        }
        hidden[j] = (int8_t)quantized;
    }

    for (unsigned j = 0; j < OUTPUT_COUNT; ++j) {
        int32_t sum = bias2[j];
        for (unsigned i = 0; i < HIDDEN_COUNT; ++i) {
            sum += (int32_t)hidden[i] * (int32_t)weights2[j][i];
        }
        accumulators[j] = sum;
        scores[j] = f32_to_f16((float)sum * 0.125f);
    }

    unsigned predicted = 0;
    for (unsigned j = 1; j < OUTPUT_COUNT; ++j) {
        if (accumulators[j] > accumulators[predicted]) {
            predicted = j;
        }
    }

    uint64_t accumulator_hash = UINT64_C(14695981039346656037);
    uint64_t result_hash = accumulator_hash;
    for (unsigned i = 0; i < OUTPUT_COUNT; ++i) {
        hash_u32_le(&accumulator_hash, (uint32_t)accumulators[i]);
        hash_u32_le(&result_hash, (uint32_t)accumulators[i]);
    }
    for (unsigned i = 0; i < OUTPUT_COUNT; ++i) {
        hash_u16_le(&result_hash, scores[i]);
    }
    hash_u32_le(&result_hash, predicted);

    fputs("accumulators=", stdout);
    for (unsigned i = 0; i < OUTPUT_COUNT; ++i) {
        printf("%s%" PRId32, i == 0 ? "" : ",", accumulators[i]);
    }
    putchar('\n');
    fputs("scores_f16=", stdout);
    for (unsigned i = 0; i < OUTPUT_COUNT; ++i) {
        printf("%s%04x", i == 0 ? "" : ",", scores[i]);
    }
    putchar('\n');
    printf("predicted_class=%u\n", predicted);
    printf("accumulator_fnv64=%016" PRIx64 "\n", accumulator_hash);
    printf("result=%016" PRIx64 "\n", result_hash);
    return 0;
}
