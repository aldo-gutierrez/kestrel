#include <inttypes.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

enum {
    BLOCK_COUNT = 16,
    LITERAL_SIZE = 96,
    INPUT_CAPACITY = BLOCK_COUNT * LITERAL_SIZE + BLOCK_COUNT * 3 +
                     BLOCK_COUNT * (BLOCK_COUNT - 1) / 2 + 130,
    ENCODED_CAPACITY = INPUT_CAPACITY + 32,
};

static size_t generate_input(uint8_t *input) {
    size_t length = 0;

    for (uint64_t block = 0; block < BLOCK_COUNT; ++block) {
        for (uint64_t i = 0; i < LITERAL_SIZE; ++i) {
            input[length++] =
                (uint8_t)(31 * block + 73 * i + 19);
        }
        const size_t run_length = (size_t)(3 + block);
        const uint8_t run_value = (uint8_t)(17 * block);
        memset(input + length, run_value, run_length);
        length += run_length;
    }

    memset(input + length, 0xA5, 130);
    return length + 130;
}

static size_t count_run(const uint8_t *input, size_t length, size_t start) {
    size_t count = 1;
    while (count < 130 && start + count < length &&
           input[start + count] == input[start]) {
        ++count;
    }
    return count;
}

static bool encode(const uint8_t *input, size_t input_length,
                   uint8_t *encoded, size_t encoded_capacity,
                   size_t *encoded_length) {
    size_t in = 0;
    size_t out = 0;

    while (in < input_length) {
        const size_t run = count_run(input, input_length, in);
        if (run >= 3) {
            if (encoded_capacity - out < 2) {
                return false;
            }
            encoded[out++] = (uint8_t)(0x80 | (run - 3));
            encoded[out++] = input[in];
            in += run;
            continue;
        }

        const size_t start = in;
        size_t literal_length = 0;
        while (in < input_length && literal_length < 128) {
            if (literal_length != 0 && count_run(input, input_length, in) >= 3) {
                break;
            }
            ++in;
            ++literal_length;
        }

        if (encoded_capacity - out < literal_length + 1) {
            return false;
        }
        encoded[out++] = (uint8_t)(literal_length - 1);
        memcpy(encoded + out, input + start, literal_length);
        out += literal_length;
    }

    *encoded_length = out;
    return true;
}

static bool decode(const uint8_t *encoded, size_t encoded_length,
                   uint8_t *output, size_t output_capacity,
                   size_t *output_length) {
    size_t in = 0;
    size_t out = 0;

    while (in < encoded_length) {
        const uint8_t control = encoded[in++];
        if ((control & 0x80) == 0) {
            const size_t count = (size_t)control + 1;
            if (count > encoded_length - in || count > output_capacity - out) {
                return false;
            }
            memcpy(output + out, encoded + in, count);
            in += count;
            out += count;
        } else {
            const size_t count = (size_t)(control & 0x7F) + 3;
            if (in == encoded_length || count > output_capacity - out) {
                return false;
            }
            memset(output + out, encoded[in++], count);
            out += count;
        }
    }

    *output_length = out;
    return true;
}

static uint64_t fnv1a64(const uint8_t *bytes, size_t length) {
    uint64_t hash = UINT64_C(14695981039346656037);
    for (size_t i = 0; i < length; ++i) {
        hash ^= bytes[i];
        hash *= UINT64_C(1099511628211);
    }
    return hash;
}

static uint64_t rotate_left(uint64_t value, unsigned shift) {
    return (value << shift) | (value >> (64 - shift));
}

static bool rejects_malformed_packets(void) {
    const uint8_t truncated_literal[] = {0x00};
    const uint8_t truncated_run[] = {0x80};
    const uint8_t one_literal[] = {0x00, 0x55};
    uint8_t output[1];
    size_t output_length = 0;

    return !decode(truncated_literal, sizeof(truncated_literal), output,
                   sizeof(output), &output_length) &&
           !decode(truncated_run, sizeof(truncated_run), output,
                   sizeof(output), &output_length) &&
           !decode(one_literal, sizeof(one_literal), output, 0, &output_length);
}

int main(void) {
    uint8_t input[INPUT_CAPACITY];
    uint8_t encoded[ENCODED_CAPACITY];
    uint8_t decoded[INPUT_CAPACITY];
    size_t encoded_length = 0;
    size_t decoded_length = 0;
    const size_t input_length = generate_input(input);

    if (input_length != INPUT_CAPACITY ||
        !encode(input, input_length, encoded, sizeof(encoded), &encoded_length) ||
        !decode(encoded, encoded_length, decoded, sizeof(decoded), &decoded_length) ||
        decoded_length != input_length ||
        memcmp(input, decoded, input_length) != 0 ||
        !rejects_malformed_packets()) {
        fputs("RLE workload failed validation\n", stderr);
        return 1;
    }

    const uint64_t input_hash = fnv1a64(input, input_length);
    const uint64_t encoded_hash = fnv1a64(encoded, encoded_length);
    const uint64_t decoded_hash = fnv1a64(decoded, decoded_length);
    const uint64_t result =
        input_hash ^ rotate_left(encoded_hash, 17) ^
        rotate_left(decoded_hash, 37) ^ (uint64_t)encoded_length;

    printf("input_len=%zu\n", input_length);
    printf("encoded_len=%zu\n", encoded_length);
    printf("input_fnv64=%016" PRIx64 "\n", input_hash);
    printf("encoded_fnv64=%016" PRIx64 "\n", encoded_hash);
    printf("decoded_fnv64=%016" PRIx64 "\n", decoded_hash);
    printf("roundtrip=true\n");
    printf("result=%016" PRIx64 "\n", result);
    fputs("encoded_hex=", stdout);
    for (size_t i = 0; i < encoded_length; ++i) {
        printf("%02x", encoded[i]);
    }
    putchar('\n');
    return 0;
}
