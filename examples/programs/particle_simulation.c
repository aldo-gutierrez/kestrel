#include <inttypes.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

enum {
    PARTICLE_COUNT = 9,
    DIMENSIONS = 3,
    STEP_COUNT = 10,
};

typedef struct {
    double positions[PARTICLE_COUNT][DIMENSIONS];
    double velocities[PARTICLE_COUNT][DIMENSIONS];
    double energy;
} SimulationResult;

static void initialize(
    double positions[PARTICLE_COUNT][DIMENSIONS],
    double velocities[PARTICLE_COUNT][DIMENSIONS],
    double masses[PARTICLE_COUNT]) {
    for (unsigned i = 0; i < PARTICLE_COUNT; ++i) {
        masses[i] = 1.0 + (double)i / 8.0;
        for (unsigned d = 0; d < DIMENSIONS; ++d) {
            positions[i][d] = (double)((int)((7 * i + 11 * d) % 17) - 8) / 8.0;
            velocities[i][d] = (double)((int)((5 * i + 3 * d) % 13) - 6) / 64.0;
        }
    }
}

static SimulationResult simulate(unsigned steps, bool edge_case) {
    const double dt = 1.0 / 64.0;
    const double epsilon = 1.0 / 16.0;
    double masses[PARTICLE_COUNT];
    SimulationResult result = {0};
    initialize(result.positions, result.velocities, masses);

    if (edge_case) {
        memcpy(result.positions[1], result.positions[0], sizeof(result.positions[0]));
        memset(result.velocities[0], 0, sizeof(result.velocities[0]));
        memset(result.velocities[1], 0, sizeof(result.velocities[1]));
    }

    for (unsigned step = 0; step < steps; ++step) {
        double acceleration[PARTICLE_COUNT][DIMENSIONS] = {{0}};
        for (unsigned i = 0; i < PARTICLE_COUNT; ++i) {
            for (unsigned j = 0; j < PARTICLE_COUNT; ++j) {
                if (i == j) {
                    continue;
                }
                double delta[DIMENSIONS];
                double r2 = 0.0;
                for (unsigned d = 0; d < DIMENSIONS; ++d) {
                    delta[d] = result.positions[j][d] - result.positions[i][d];
                    r2 += delta[d] * delta[d];
                }
                r2 += epsilon;
                const double scale = masses[j] / (r2 * sqrt(r2));
                for (unsigned d = 0; d < DIMENSIONS; ++d) {
                    acceleration[i][d] = fma(delta[d], scale, acceleration[i][d]);
                }
            }
        }

        for (unsigned i = 0; i < PARTICLE_COUNT; ++i) {
            for (unsigned d = 0; d < DIMENSIONS; ++d) {
                double velocity =
                    fma(dt, acceleration[i][d], result.velocities[i][d]);
                velocity = fmax(-2.0, fmin(velocity, 2.0));
                result.velocities[i][d] = velocity;
                result.positions[i][d] = fma(dt, velocity, result.positions[i][d]);
            }
        }
    }

    for (unsigned i = 0; i < PARTICLE_COUNT; ++i) {
        double speed_squared = result.velocities[i][0] * result.velocities[i][0];
        speed_squared += result.velocities[i][1] * result.velocities[i][1];
        speed_squared += result.velocities[i][2] * result.velocities[i][2];
        result.energy += 0.5 * masses[i] * speed_squared;
    }
    return result;
}

static void hash_byte(uint64_t *hash, uint8_t byte) {
    *hash ^= byte;
    *hash *= UINT64_C(1099511628211);
}

static void hash_state_value(uint64_t *hash, double value) {
    const int64_t quantized = (int64_t)nearbyint(value * 1.0e10);
    const uint64_t bits = (uint64_t)quantized;
    for (unsigned shift = 0; shift < 64; shift += 8) {
        hash_byte(hash, (uint8_t)(bits >> shift));
    }
}

static uint64_t fingerprint(const SimulationResult *result) {
    uint64_t hash = UINT64_C(14695981039346656037);
    for (unsigned i = 0; i < PARTICLE_COUNT; ++i) {
        for (unsigned d = 0; d < DIMENSIONS; ++d) {
            hash_state_value(&hash, result->positions[i][d]);
        }
    }
    for (unsigned i = 0; i < PARTICLE_COUNT; ++i) {
        for (unsigned d = 0; d < DIMENSIONS; ++d) {
            hash_state_value(&hash, result->velocities[i][d]);
        }
    }
    hash_state_value(&hash, result->energy);
    return hash;
}

static bool finite_result(const SimulationResult *result) {
    for (unsigned i = 0; i < PARTICLE_COUNT; ++i) {
        for (unsigned d = 0; d < DIMENSIONS; ++d) {
            if (!isfinite(result->positions[i][d]) ||
                !isfinite(result->velocities[i][d])) {
                return false;
            }
        }
    }
    return isfinite(result->energy);
}

int main(void) {
    const SimulationResult result = simulate(STEP_COUNT, false);
    const SimulationResult edge_case = simulate(1, true);
    if (!finite_result(&edge_case)) {
        fputs("particle edge-case validation failed\n", stderr);
        return 1;
    }

    fputs("positions=", stdout);
    for (unsigned i = 0; i < PARTICLE_COUNT; ++i) {
        for (unsigned d = 0; d < DIMENSIONS; ++d) {
            printf("%s%.17e", i == 0 && d == 0 ? "" : ",", result.positions[i][d]);
        }
    }
    putchar('\n');
    fputs("velocities=", stdout);
    for (unsigned i = 0; i < PARTICLE_COUNT; ++i) {
        for (unsigned d = 0; d < DIMENSIONS; ++d) {
            printf("%s%.17e", i == 0 && d == 0 ? "" : ",", result.velocities[i][d]);
        }
    }
    putchar('\n');
    printf("energy=%.17e\n", result.energy);
    printf("result=%016" PRIx64 "\n", fingerprint(&result));
    return 0;
}
