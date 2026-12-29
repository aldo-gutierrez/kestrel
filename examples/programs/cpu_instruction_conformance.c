#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>

int main(void) {
    const int8_t lhs[32] = {
        2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
        2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    };
    const int8_t rhs[32] = {
        3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
        3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
    };
    const int32_t table[8] = {10, 20, 30, 40, 50, 60, 70, 80};
    int64_t dot_sum = 0;
    int64_t gather_sum = 0;
    for (unsigned lane = 0; lane < 8; ++lane) {
        for (unsigned byte = 0; byte < 4; ++byte) {
            dot_sum += (int32_t)lhs[lane * 4 + byte] * rhs[lane * 4 + byte];
        }
        gather_sum += table[lane];
    }
    const uint64_t result = 42u + (uint64_t)dot_sum + (uint64_t)gather_sum;
    printf("result=%016" PRIx64 "\n", result);
    return 0;
}
