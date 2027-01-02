pub(super) fn emit(output: &mut String, exceptions_enabled: bool) {
    output.push_str(
        "\
_Alignas(32) static _Thread_local uint8_t kbc_stack[KBC_STACK_LEN];
static _Thread_local bool kbc_running;

static uint8_t *kbc_heap;
static void *kbc_heap_storage;
static size_t kbc_heap_size;
static atomic_uint kbc_heap_users;

/* The host must start workers after allocation and join them before freeing. */
void *kbc_heap_alloc(size_t size) {
    unsigned expected = 0;
    if (!atomic_compare_exchange_strong(&kbc_heap_users, &expected, UINT_MAX)) return NULL;
    void *result = NULL;
    if (kbc_heap == NULL && size != 0 && size <= SIZE_MAX - 31u) {
        kbc_heap_storage = calloc(1, size + 31u);
        if (kbc_heap_storage != NULL) {
            kbc_heap = (uint8_t *)(((uintptr_t)kbc_heap_storage + 31u) & ~(uintptr_t)31u);
            kbc_heap_size = size;
        }
        result = kbc_heap;
    }
    atomic_store(&kbc_heap_users, 0);
    return result;
}

int kbc_heap_free(void *ptr) {
    unsigned expected = 0;
    if (!atomic_compare_exchange_strong(&kbc_heap_users, &expected, UINT_MAX)) return 0;
    int result = 0;
    if (ptr != NULL && ptr == kbc_heap) {
        free(kbc_heap_storage);
        kbc_heap_storage = NULL;
        kbc_heap = NULL;
        kbc_heap_size = 0;
        result = 1;
    }
    atomic_store(&kbc_heap_users, 0);
    return result;
}

static inline _Noreturn void kbc_fail(const char *message) {
    fprintf(stderr, \"KBC AOT: %s\\n\", message);
    exit(1);
}

static inline _Noreturn void kbc_trap(uint32_t code) {
    fprintf(stderr, \"KBC trap %\" PRIu32 \"\\n\", code);
    exit(1);
}

static inline void kbc_enter_callback(void) {
    unsigned users = atomic_load(&kbc_heap_users);
    do {
        if (users >= UINT_MAX - 1) kbc_fail(\"heap is being modified or too many callbacks\");
    } while (!atomic_compare_exchange_weak(&kbc_heap_users, &users, users + 1));
}

static inline bool kbc_contains(uintptr_t base, size_t size, uintptr_t address, size_t length) {
    if (address < base) {
        return false;
    }
    const uintptr_t offset = address - base;
    return offset <= size && length <= size - (size_t)offset;
}

static inline bool kbc_can_read(uint64_t address, size_t length) {
#if UINTPTR_MAX < UINT64_MAX
    if (address > UINTPTR_MAX) return false;
#endif
    const uintptr_t ptr = (uintptr_t)address;
    return kbc_contains((uintptr_t)kbc_globals, KBC_GLOBALS_LEN, ptr, length)
            || kbc_contains((uintptr_t)kbc_rodata, KBC_RODATA_LEN, ptr, length)
            || kbc_contains((uintptr_t)kbc_tls, KBC_TLS_LEN, ptr, length)
            || kbc_contains((uintptr_t)kbc_stack, KBC_STACK_LEN, ptr, length)
            || (kbc_heap != NULL && kbc_contains((uintptr_t)kbc_heap, kbc_heap_size, ptr, length));
}

static inline const uint8_t *kbc_read_ptr(uint64_t address, size_t length) {
    if (kbc_can_read(address, length)) return (const uint8_t *)(uintptr_t)address;
    kbc_fail(\"memory read is outside module memory\");
}

static inline bool kbc_can_write(uint64_t address, size_t length) {
#if UINTPTR_MAX < UINT64_MAX
    if (address > UINTPTR_MAX) return false;
#endif
    const uintptr_t ptr = (uintptr_t)address;
    return kbc_contains((uintptr_t)kbc_globals, KBC_GLOBALS_LEN, ptr, length)
            || kbc_contains((uintptr_t)kbc_tls, KBC_TLS_LEN, ptr, length)
            || kbc_contains((uintptr_t)kbc_stack, KBC_STACK_LEN, ptr, length)
            || (kbc_heap != NULL && kbc_contains((uintptr_t)kbc_heap, kbc_heap_size, ptr, length));
}

static inline uint8_t *kbc_write_ptr(uint64_t address, size_t length) {
    if (kbc_can_write(address, length)) return (uint8_t *)(uintptr_t)address;
    kbc_fail(\"memory write is outside writable module memory\");
}

static inline uint64_t kbc_load(uint64_t address, unsigned width, bool is_signed) {
    uint64_t value = 0;
    memcpy(&value, kbc_read_ptr(address, width), width);
    if (is_signed && width < sizeof(value)) {
        const unsigned shift = 64u - width * 8u;
        value = (uint64_t)(((int64_t)(value << shift)) >> shift);
    }
    return value;
}

static inline void kbc_store(uint64_t address, unsigned width, uint64_t value) {
    memcpy(kbc_write_ptr(address, width), &value, width);
}

static inline uint64_t kbc_addr_add(uint64_t base, int64_t displacement) {
    if (displacement >= 0) {
        const uint64_t amount = (uint64_t)displacement;
        if (base > UINT64_MAX - amount) {
            kbc_fail(\"memory address overflows\");
        }
        return base + amount;
    }
    const uint64_t amount = (uint64_t)(-(displacement + 1)) + 1u;
    if (base < amount) {
        kbc_fail(\"memory address underflows\");
    }
    return base - amount;
}

static inline uint64_t kbc_addr_index(uint64_t base, uint64_t index, unsigned scale) {
    if (scale > 3u || index > (UINT64_MAX >> scale)) {
        kbc_fail(\"scaled memory offset overflows\");
    }
    const uint64_t offset = index << scale;
    if (base > UINT64_MAX - offset) {
        kbc_fail(\"memory address overflows\");
    }
    return base + offset;
}

static inline float kbc_get_f32(uint8_t vr[16][32], unsigned reg) {
    float value;
    memcpy(&value, vr[reg], sizeof(value));
    return value;
}

static inline double kbc_get_f64(uint8_t vr[16][32], unsigned reg) {
    double value;
    memcpy(&value, vr[reg], sizeof(value));
    return value;
}

static inline void kbc_set_f32(uint8_t vr[16][32], unsigned reg, float value) {
    memcpy(vr[reg], &value, sizeof(value));
}

static inline void kbc_set_f64(uint8_t vr[16][32], unsigned reg, double value) {
    memcpy(vr[reg], &value, sizeof(value));
}

static inline uint64_t kbc_vread(const uint8_t *vector, unsigned lane, unsigned width) {
    uint64_t value = 0;
    memcpy(&value, vector + lane * width, width);
    return value;
}

static inline void kbc_vwrite(uint8_t *vector, unsigned lane, unsigned width, uint64_t value) {
    memcpy(vector + lane * width, &value, width);
}

static inline float kbc_bits_f32(uint32_t bits) {
    float value;
    memcpy(&value, &bits, sizeof(value));
    return value;
}

static inline float kbc_get_r_f32(uint64_t r[16], unsigned reg) {
    return kbc_bits_f32((uint32_t)r[reg]);
}

static inline uint64_t kbc_f32_bits(float value) {
    uint32_t bits;
    memcpy(&bits, &value, sizeof(bits));
    return (uint64_t)bits;
}

static inline void kbc_set_r_f32(uint64_t r[16], unsigned reg, float value) {
    r[reg] = kbc_f32_bits(value);
}

static inline double kbc_bits_f64(uint64_t bits) {
    double value;
    memcpy(&value, &bits, sizeof(value));
    return value;
}

static inline uint64_t kbc_vmask(unsigned width) {
    return width == 8 ? UINT64_MAX : (UINT64_C(1) << (width * 8u)) - 1u;
}

static inline int64_t kbc_vsign(uint64_t value, unsigned bits) {
    if (bits == 64) return (int64_t)value;
    const unsigned shift = 64u - bits;
    return (int64_t)(value << shift) >> shift;
}

static inline uint64_t kbc_mulh_u64(uint64_t a, uint64_t b) {
    const uint64_t a_low = (uint32_t)a;
    const uint64_t a_high = a >> 32;
    const uint64_t b_low = (uint32_t)b;
    const uint64_t b_high = b >> 32;
    const uint64_t low_product = a_low * b_low;
    const uint64_t cross_a = a_low * b_high;
    const uint64_t cross_b = a_high * b_low;
    const uint64_t middle = (low_product >> 32) + (uint32_t)cross_a + (uint32_t)cross_b;
    return a_high * b_high + (cross_a >> 32) + (cross_b >> 32) + (middle >> 32);
}

static inline uint64_t kbc_mulh_s64(uint64_t a, uint64_t b) {
    uint64_t high = kbc_mulh_u64(a, b);
    if ((a >> 63) != 0) high -= b;
    if ((b >> 63) != 0) high -= a;
    return high;
}

static inline uint64_t kbc_avg_u64(uint64_t a, uint64_t b) {
    return (a >> 1) + (b >> 1) + (((a & 1u) + (b & 1u) + 1u) >> 1);
}

static inline int64_t kbc_floor_half_s64(int64_t value) {
    return value >= 0 ? value / 2 : -((-(value + 1)) / 2) - 1;
}

static inline int64_t kbc_avg_s64(int64_t a, int64_t b) {
    const int64_t half_a = kbc_floor_half_s64(a);
    const int64_t half_b = kbc_floor_half_s64(b);
    const uint64_t remainder = (uint64_t)(a - half_a * 2) + (uint64_t)(b - half_b * 2);
    return half_a + half_b + (int64_t)((remainder + 1u) / 2u);
}

static inline uint64_t kbc_vgather_address(
    uint64_t base, uint64_t index, unsigned width, unsigned scale, bool is_unsigned) {
    if (is_unsigned) {
        return kbc_addr_index(base, index, scale);
    }
    const int64_t signed_index = kbc_vsign(index, width * 8u);
    if (signed_index >= 0) {
        return kbc_addr_index(base, (uint64_t)signed_index, scale);
    }
    const uint64_t magnitude = (uint64_t)(-(signed_index + 1)) + 1u;
    if (scale > 3u || magnitude > (UINT64_MAX >> scale)) {
        kbc_fail(\"vector gather address overflows\");
    }
    const uint64_t offset = magnitude << scale;
    if (base < offset) {
        kbc_fail(\"vector gather address overflows\");
    }
    return base - offset;
}

static inline float kbc_f16_to_f32(uint16_t bits) {
    const uint32_t sign = ((uint32_t)bits & 0x8000u) << 16;
    const uint32_t exponent = (bits >> 10) & 0x1Fu;
    const uint32_t mantissa = bits & 0x03FFu;
    uint32_t result;
    if (exponent == 0) {
        if (mantissa == 0) {
            result = sign;
        } else {
            uint32_t value = mantissa;
            uint32_t adjusted = 113u;
            while ((value & 0x0400u) == 0) {
                value <<= 1;
                --adjusted;
            }
            result = sign | (adjusted << 23) | ((value & 0x03FFu) << 13);
        }
    } else if (exponent == 0x1Fu) {
        result = sign | 0x7F800000u;
        if (mantissa != 0) result |= 0x7FC00000u | (mantissa << 13);
    } else {
        result = sign | ((exponent + 112u) << 23) | (mantissa << 13);
    }
    return kbc_bits_f32(result);
}

static inline float kbc_bf16_to_f32(uint16_t bits) {
    uint32_t result = (uint32_t)bits << 16;
    if ((bits & 0x7F80u) == 0x7F80u && (bits & 0x007Fu) != 0) {
        result |= 0x00400000u;
    }
    return kbc_bits_f32(result);
}

static inline uint16_t kbc_f32_to_f16(float value) {
    uint32_t bits;
    memcpy(&bits, &value, sizeof(bits));
    const uint16_t sign = (uint16_t)((bits >> 16) & 0x8000u);
    const int exponent = (int)((bits >> 23) & 0xFFu);
    const uint32_t mantissa = bits & 0x007FFFFFu;
    if (exponent == 0xFF) {
        return mantissa == 0 ? (uint16_t)(sign | 0x7C00u)
            : (uint16_t)(sign | 0x7E00u | (mantissa >> 13));
    }
    if (exponent == 0) return sign;
    const int half_exponent = exponent - 112;
    if (half_exponent >= 31) return (uint16_t)(sign | 0x7C00u);
    if (half_exponent <= 0) {
        if (half_exponent < -10) return sign;
        const uint32_t significand = mantissa | 0x00800000u;
        const unsigned shift = (unsigned)(14 - half_exponent);
        const uint32_t halfway = UINT32_C(1) << (shift - 1);
        const uint32_t remainder = significand & ((UINT32_C(1) << shift) - 1u);
        const uint32_t quotient = significand >> shift;
        const bool round_up = remainder > halfway
            || (remainder == halfway && (quotient & 1u) != 0);
        return (uint16_t)(sign | (uint16_t)(quotient + (uint32_t)round_up));
    }
    const uint32_t remainder = mantissa & 0x1FFFu;
    const uint32_t quotient = mantissa >> 13;
    const bool round_up = remainder > 0x1000u
        || (remainder == 0x1000u && (quotient & 1u) != 0);
    return (uint16_t)(sign | (uint16_t)(((uint32_t)half_exponent << 10)
        + quotient + (uint32_t)round_up));
}

static inline uint16_t kbc_f32_to_bf16(float value) {
    uint32_t bits;
    memcpy(&bits, &value, sizeof(bits));
    if (isnan(value)) return (uint16_t)((bits >> 16) | 0x0040u);
    const uint32_t bias = 0x7FFFu + ((bits >> 16) & 1u);
    return (uint16_t)((bits + bias) >> 16);
}

static inline uint64_t kbc_narrow_integer(
    uint64_t value, unsigned source_bits, unsigned destination_bits, bool is_signed, bool saturate) {
    const uint64_t mask = (UINT64_C(1) << destination_bits) - 1u;
    if (!saturate) return value & mask;
    if (is_signed) {
        const int64_t signed_value = kbc_vsign(value, source_bits);
        const int64_t minimum = -(INT64_C(1) << (destination_bits - 1));
        const int64_t maximum = (INT64_C(1) << (destination_bits - 1)) - 1;
        if (signed_value < minimum) return (uint64_t)minimum & mask;
        if (signed_value > maximum) return (uint64_t)maximum;
        return (uint64_t)signed_value & mask;
    }
    return value < mask ? value : mask;
}

static inline double kbc_min_f64(double a, double b) {
    if (isnan(a)) return b;
    if (isnan(b)) return a;
    if (a == 0.0 && b == 0.0 && (signbit(a) || signbit(b))) return -0.0;
    return a < b ? a : b;
}

static inline double kbc_max_f64(double a, double b) {
    if (isnan(a)) return b;
    if (isnan(b)) return a;
    if (a == 0.0 && b == 0.0 && (!signbit(a) || !signbit(b))) return 0.0;
    return a > b ? a : b;
}

static inline float kbc_min_f32(float a, float b) {
    if (isnan(a)) return b;
    if (isnan(b)) return a;
    if (a == 0.0f && b == 0.0f && (signbit(a) || signbit(b))) return -0.0f;
    return a < b ? a : b;
}

static inline float kbc_max_f32(float a, float b) {
    if (isnan(a)) return b;
    if (isnan(b)) return a;
    if (a == 0.0f && b == 0.0f && (!signbit(a) || !signbit(b))) return 0.0f;
    return a > b ? a : b;
}

static inline uint64_t kbc_clz64(uint64_t value) {
    if (value == 0) return 64;
    uint64_t count = 0;
    while ((value & (UINT64_C(1) << 63)) == 0) {
        value <<= 1;
        ++count;
    }
    return count;
}

static inline uint64_t kbc_ctz64(uint64_t value) {
    if (value == 0) return 64;
    uint64_t count = 0;
    while ((value & 1u) == 0) {
        value >>= 1;
        ++count;
    }
    return count;
}

static inline uint64_t kbc_popcnt64(uint64_t value) {
    uint64_t count = 0;
    while (value != 0) {
        value &= value - 1;
        ++count;
    }
    return count;
}

static inline uint64_t kbc_clz32(uint32_t value) {
    if (value == 0) return 32;
    uint64_t count = 0;
    while ((value & (UINT32_C(1) << 31)) == 0) {
        value <<= 1;
        ++count;
    }
    return count;
}

static inline uint64_t kbc_ctz32(uint32_t value) {
    if (value == 0) return 32;
    uint64_t count = 0;
    while ((value & 1u) == 0) {
        value >>= 1;
        ++count;
    }
    return count;
}

static inline uint64_t kbc_popcnt32(uint32_t value) {
    uint64_t count = 0;
    while (value != 0) {
        value &= value - 1;
        ++count;
    }
    return count;
}

static inline uint64_t kbc_bswap(uint64_t value, unsigned width) {
    uint64_t result = 0;
    for (unsigned i = 0; i < width; ++i) {
        result = (result << 8) | ((value >> (i * 8)) & 0xFFu);
    }
    return result;
}

typedef struct {
    uint64_t value;
    bool overflow;
} kbc_alu_result;

static inline kbc_alu_result kbc_alu_ovf(
    uint64_t a, uint64_t b, unsigned operation, bool is_signed, bool width32) {
    kbc_alu_result result;
    if (width32) {
        const uint32_t ua = (uint32_t)a;
        const uint32_t ub = (uint32_t)b;
        if (is_signed) {
            const int64_t sa = (int32_t)ua;
            const int64_t sb = (int32_t)ub;
            int64_t wide;
            if (operation == 0) wide = sa + sb;
            else if (operation == 1) wide = sa - sb;
            else wide = sa * sb;
            result.value = (uint64_t)(int64_t)(int32_t)wide;
            result.overflow = wide < INT32_MIN || wide > INT32_MAX;
        } else {
            const uint64_t wide = operation == 0 ? (uint64_t)ua + ub
                : operation == 1 ? (ua >= ub ? ua - ub : (uint64_t)ua - ub)
                : (uint64_t)ua * ub;
            result.value = (uint32_t)wide;
            result.overflow = operation == 0 ? wide > UINT32_MAX
                : operation == 1 ? ua < ub : wide > UINT32_MAX;
        }
        return result;
    }
    if (is_signed) {
        int64_t signed_result;
        result.overflow = operation == 0
            ? __builtin_add_overflow((int64_t)a, (int64_t)b, &signed_result)
            : operation == 1
                ? __builtin_sub_overflow((int64_t)a, (int64_t)b, &signed_result)
                : __builtin_mul_overflow((int64_t)a, (int64_t)b, &signed_result);
        result.value = (uint64_t)signed_result;
    } else {
        result.value = operation == 0 ? a + b : operation == 1 ? a - b : a * b;
        result.overflow = operation == 0 ? result.value < a
            : operation == 1 ? a < b : (b != 0 && a > UINT64_MAX / b);
    }
    return result;
}

static inline uint64_t kbc_f2i_sat(double value, unsigned width, bool is_signed) {
    if (isnan(value)) return 0;
    if (is_signed) {
        if (width == 64) {
            if (value >= 0x1p63) return (uint64_t)INT64_MAX;
            if (value <= -0x1p63) return (uint64_t)INT64_MIN;
            return (uint64_t)(int64_t)value;
        }
        const int64_t minimum = -(INT64_C(1) << (width - 1));
        const int64_t maximum = (INT64_C(1) << (width - 1)) - 1;
        if (value <= (double)minimum) return (uint64_t)minimum;
        if (value >= (double)maximum) return (uint64_t)maximum;
        return (uint64_t)(int64_t)value;
    }
    if (value <= 0.0) return 0;
    if (width == 64) {
        if (value >= 0x1p64) return UINT64_MAX;
        return (uint64_t)value;
    }
    const uint64_t limit = UINT64_C(1) << width;
    if (value >= (double)limit) return limit - 1;
    return (uint64_t)value;
}

",
    );
    if exceptions_enabled {
        output.push_str(
            "\
typedef struct kbc_exception {
    uint32_t tag;
    uint64_t gpr_payload[8];
    uint8_t vector_payload[8][32];
    struct kbc_exception *next;
} kbc_exception;

static _Thread_local kbc_exception *kbc_live_exceptions;

static inline kbc_exception *kbc_exception_create(
        uint32_t tag, const uint64_t r[16], const uint8_t vr[16][32]) {
    kbc_exception *exception = (kbc_exception *)calloc(1, sizeof(*exception));
    if (exception == NULL) kbc_fail(\"out of memory while allocating KBC exception\");
    exception->tag = tag;
    memcpy(exception->gpr_payload, r, sizeof(exception->gpr_payload));
    memcpy(exception->vector_payload, vr, sizeof(exception->vector_payload));
    return exception;
}

static inline kbc_exception *kbc_exception_take(uint64_t handle) {
    if (handle == 0) kbc_trap(0);
    kbc_exception **cursor = &kbc_live_exceptions;
    while (*cursor != NULL && (uint64_t)(uintptr_t)*cursor != handle) {
        cursor = &(*cursor)->next;
    }
    if (*cursor == NULL) kbc_trap(0);
    kbc_exception *exception = *cursor;
    *cursor = exception->next;
    exception->next = NULL;
    return exception;
}

static inline uint64_t kbc_exception_register(kbc_exception *exception) {
    exception->next = kbc_live_exceptions;
    kbc_live_exceptions = exception;
    return (uint64_t)(uintptr_t)exception;
}

static inline void kbc_exception_release(kbc_exception *exception) {
    free(exception);
}

",
        );
    }
}
