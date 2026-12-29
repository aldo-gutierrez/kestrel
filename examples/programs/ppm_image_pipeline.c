#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

enum {
    WIDTH = 19,
    HEIGHT = 13,
    PIXELS = WIDTH * HEIGHT,
    RGB_BYTES = PIXELS * 3,
    PAD_WIDTH = WIDTH + 2,
    PAD_HEIGHT = HEIGHT + 2,
};

static uint64_t fnv1a64_update(uint64_t hash, const uint8_t *bytes, size_t length) {
    for (size_t i = 0; i < length; ++i) {
        hash ^= bytes[i];
        hash *= UINT64_C(1099511628211);
    }
    return hash;
}

int main(void) {
    uint8_t rgb[RGB_BYTES];
    uint8_t grayscale[PIXELS];
    uint8_t padded[PAD_WIDTH * PAD_HEIGHT];
    uint8_t blurred[PIXELS];
    uint8_t gamma[256];
    uint8_t output[PIXELS];
    uint8_t packed_output[PIXELS];
    uint64_t histogram[16] = {0};
    uint64_t lit_count = 0;

    for (unsigned y = 0; y < HEIGHT; ++y) {
        for (unsigned x = 0; x < WIDTH; ++x) {
            const size_t pixel = (size_t)y * WIDTH + x;
            rgb[3 * pixel] = (uint8_t)(17 * x + 13 * y + 29);
            rgb[3 * pixel + 1] = (uint8_t)(7 * x + 23 * y + 71);
            rgb[3 * pixel + 2] = (uint8_t)(31 * x + 5 * y + 11);
            const unsigned red = rgb[3 * pixel];
            const unsigned green = rgb[3 * pixel + 1];
            const unsigned blue = rgb[3 * pixel + 2];
            grayscale[pixel] =
                (uint8_t)((77 * red + 150 * green + 29 * blue + 128) >> 8);
        }
    }

    for (unsigned y = 0; y < PAD_HEIGHT; ++y) {
        const unsigned source_y = y == 0 ? 0 : (y == PAD_HEIGHT - 1 ? HEIGHT - 1 : y - 1);
        for (unsigned x = 0; x < PAD_WIDTH; ++x) {
            const unsigned source_x = x == 0 ? 0 : (x == PAD_WIDTH - 1 ? WIDTH - 1 : x - 1);
            padded[(size_t)y * PAD_WIDTH + x] =
                grayscale[(size_t)source_y * WIDTH + source_x];
        }
    }

    for (unsigned y = 0; y < HEIGHT; ++y) {
        for (unsigned x = 0; x < WIDTH; ++x) {
            const size_t center = (size_t)(y + 1) * PAD_WIDTH + x + 1;
            unsigned sum = 0;
            for (unsigned dy = 0; dy < 3; ++dy) {
                for (unsigned dx = 0; dx < 3; ++dx) {
                    sum += padded[center + (size_t)dy * PAD_WIDTH + dx - PAD_WIDTH - 1];
                }
            }
            blurred[(size_t)y * WIDTH + x] = (uint8_t)((sum + 4) / 9);
        }
    }

    for (unsigned i = 0; i < 256; ++i) {
        gamma[i] = (uint8_t)((i * i + 127) / 255);
    }
    for (size_t i = 0; i < PIXELS; ++i) {
        const uint8_t value = gamma[blurred[i]];
        output[i] = value;
        ++histogram[value >> 4];
        lit_count += value >= 128;
    }
    memcpy(packed_output, output, sizeof(output));

    const uint64_t output_hash =
        fnv1a64_update(UINT64_C(14695981039346656037), packed_output, sizeof(packed_output));
    uint8_t summary_bytes[sizeof(histogram) + sizeof(lit_count)];
    size_t summary_index = 0;
    for (unsigned i = 0; i < 16; ++i) {
        for (unsigned byte = 0; byte < 8; ++byte) {
            summary_bytes[summary_index++] = (uint8_t)(histogram[i] >> (8 * byte));
        }
    }
    for (unsigned byte = 0; byte < 8; ++byte) {
        summary_bytes[summary_index++] = (uint8_t)(lit_count >> (8 * byte));
    }
    const uint64_t result_hash =
        fnv1a64_update(output_hash, summary_bytes, sizeof(summary_bytes));

    fputs("output_hex=", stdout);
    for (size_t i = 0; i < PIXELS; ++i) {
        printf("%02x", packed_output[i]);
    }
    putchar('\n');
    fputs("histogram=", stdout);
    for (unsigned i = 0; i < 16; ++i) {
        printf("%s%" PRIu64, i == 0 ? "" : ",", histogram[i]);
    }
    putchar('\n');
    printf("lit_count=%" PRIu64 "\n", lit_count);
    printf("output_fnv64=%016" PRIx64 "\n", output_hash);
    printf("result=%016" PRIx64 "\n", result_hash);
    return 0;
}
