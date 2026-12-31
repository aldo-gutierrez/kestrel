use std::fmt::Write as _;

use crate::{Function, Instruction, KbcError, Module};

const STACK_SIZE: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AotCpu {
    Auto,
    Sse2,
    Sse2_32,
    Sse41,
    Avx,
    Avx2,
    Arm64,
}

impl AotCpu {
    fn resolve(self) -> Option<Self> {
        match self {
            Self::Auto => {
                #[cfg(target_arch = "x86_64")]
                {
                    if std::is_x86_feature_detected!("avx2")
                        && std::is_x86_feature_detected!("fma")
                        && std::is_x86_feature_detected!("f16c")
                    {
                        return Some(Self::Avx2);
                    }
                    if std::is_x86_feature_detected!("avx") {
                        return Some(Self::Avx);
                    }
                    if std::is_x86_feature_detected!("sse4.1") {
                        return Some(Self::Sse41);
                    }
                    return std::is_x86_feature_detected!("sse2").then_some(Self::Sse2);
                }
                #[cfg(target_arch = "x86")]
                {
                    return std::is_x86_feature_detected!("sse2").then_some(Self::Sse2_32);
                }
                #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
                {
                    Some(Self::Arm64)
                }
                #[cfg(not(any(
                    target_arch = "x86_64",
                    target_arch = "x86",
                    all(target_arch = "aarch64", target_os = "macos")
                )))]
                {
                    None
                }
            }
            cpu => Some(cpu),
        }
    }

    pub fn name(self) -> &'static str {
        match self.resolve() {
            Some(Self::Sse2) => "SSE2",
            Some(Self::Sse2_32) => "SSE2-32",
            Some(Self::Sse41) => "SSE4.1",
            Some(Self::Avx) => "AVX",
            Some(Self::Avx2) => "AVX2",
            Some(Self::Arm64) => "ARM64",
            Some(Self::Auto) | None => "unsupported",
        }
    }
}

pub fn generate_c(module: &Module) -> Result<String, KbcError> {
    generate_c_for(module, AotCpu::Auto)
}

pub fn generate_c_for(module: &Module, cpu: AotCpu) -> Result<String, KbcError> {
    let cpu = cpu.resolve().ok_or_else(|| {
        KbcError("AOT auto target is not supported on this host; select an explicit target for cross-generation".into())
    })?;
    let entry_func = module
        .program
        .entry_func
        .ok_or_else(|| KbcError("AOT requires an entry function".into()))?;
    let signature = module
        .entry_signature()
        .expect("entry function was verified");
    if !signature.argument_types.is_empty()
        || signature.return_types.len() != 1
        || !matches!(signature.return_types[0], 0..=7 | 0x10 | 0x14)
    {
        return Err(KbcError(
            "AOT currently requires a no-argument entry returning one GPR-class value".into(),
        ));
    }
    validate_native_symbols(module)?;
    if module.program.has_relocations {
        return Err(KbcError(
            "AOT currently does not support modules with relocations".into(),
        ));
    }
    if module.program.tags.iter().any(|tag| tag.imported) {
        return Err(KbcError(
            "AOT currently does not support imported exception tags".into(),
        ));
    }

    let mut output = String::new();
    output.push_str(
        "#include <fenv.h>\n\
         #include <inttypes.h>\n\
         #include <math.h>\n\
         #include <limits.h>\n\
         #include <stdbool.h>\n\
         #include <stdatomic.h>\n\
         #include <stdint.h>\n\
         #include <stdio.h>\n\
         #include <stdlib.h>\n\
         #include <string.h>\n\n",
    );
    if cpu == AotCpu::Arm64 {
        crate::aot_arm64::emit_header(&mut output);
    } else {
        crate::aot_x86::emit_header(&mut output, cpu);
    }

    writeln!(output, "#define KBC_RODATA_LEN {}", module.rodata.len()).unwrap();
    writeln!(output, "#define KBC_GLOBALS_LEN {}", module.globals.len()).unwrap();
    writeln!(output, "#define KBC_TLS_LEN {}", module.tls_len()).unwrap();
    writeln!(output, "#define KBC_STACK_LEN {STACK_SIZE}\n").unwrap();
    emit_rodata(&mut output, &module.rodata);
    emit_globals(&mut output, &module.globals);
    emit_tls(&mut output, &module.tls_template);
    crate::aot_x86::emit_runtime_helpers(&mut output);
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
    for import in &module.program.imports {
        let signature = &module.program.signatures[import.signature_index];
        let parameters = c_u64_parameters(signature.argument_types.len(), false);
        writeln!(output, "extern uint64_t {}({parameters});", import.name).unwrap();
    }
    for index in 0..module.program.functions.len() {
        writeln!(
            output,
            "static inline bool kbc_fn{index}(uint64_t r[16], uint8_t vr[16][32], kbc_exception **pending);"
        )
        .unwrap();
    }
    output.push('\n');

    for (function_index, function) in module.program.functions.iter().enumerate() {
        emit_function(&mut output, module, function_index, function, cpu)?;
    }

    for export in &module.program.exports {
        let function = &module.program.functions[export.function_index];
        let signature = &module.program.signatures[function.signature_index];
        let parameters = c_u64_parameters(signature.argument_types.len(), true);
        writeln!(
            output,
            "uint64_t {}({parameters}) {{\n\
             \x20   if (kbc_running) kbc_fail(\"reentrant KBC execution on one thread\");\n\
             \x20   kbc_enter_callback();\n\
             \x20   kbc_running = true;\n\
             \x20   uint64_t r[16] = {{0}};\n\
             \x20   uint8_t vr[16][32] = {{0}};\n\
             \x20   kbc_exception *pending = NULL;\n\
             \x20   r[15] = (uint64_t)(uintptr_t)(kbc_stack + KBC_STACK_LEN);",
            export.name
        )
        .unwrap();
        for index in 0..signature.argument_types.len() {
            writeln!(output, "    r[{index}] = arg{index};").unwrap();
        }
        writeln!(
            output,
            "    if (!kbc_fn{}(r, vr, &pending)) {{\n\
             \x20       if (pending != NULL) kbc_exception_release(pending);\n\
             \x20       kbc_fail(\"uncaught KBC exception in callback\");\n\
             \x20   }}\n\
             \x20   kbc_running = false;\n\
             \x20   atomic_fetch_sub(&kbc_heap_users, 1);\n\
             \x20   return r[0];\n\
             }}",
            export.function_index
        )
        .unwrap();
    }

    writeln!(
        output,
        "int main(void) {{\n\
             \x20   kbc_runtime_init();\n\
             \x20   kbc_running = true;\n\
             \x20   uint64_t r[16] = {{0}};\n\
             \x20   uint8_t vr[16][32] = {{0}};\n\
             \x20   kbc_exception *pending = NULL;\n\
             \x20   r[15] = (uint64_t)(uintptr_t)(kbc_stack + KBC_STACK_LEN);\n\
             \x20   if (!kbc_fn{entry_func}(r, vr, &pending)) {{\n\
             \x20       if (pending != NULL) {{\n\
             \x20           fprintf(stderr, \"uncaught KBC exception tag %\" PRIu32 \"\\n\", pending->tag);\n\
             \x20           kbc_exception_release(pending);\n\
             \x20       }}\n\
             \x20       kbc_fail(\"uncaught KBC exception\");\n\
             \x20   }}\n\
             \x20   printf(\"result=%016\" PRIx64 \"\\n\", r[0]);\n\
             \x20   return 0;\n\
         }}"
    )
    .unwrap();
    Ok(output)
}

fn validate_native_symbols(module: &Module) -> Result<(), KbcError> {
    let mut names = std::collections::HashSet::new();
    for (name, signature) in module
        .program
        .imports
        .iter()
        .map(|import| {
            (
                &import.name,
                &module.program.signatures[import.signature_index],
            )
        })
        .chain(module.program.exports.iter().map(|export| {
            let function = &module.program.functions[export.function_index];
            (
                &export.name,
                &module.program.signatures[function.signature_index],
            )
        }))
    {
        let mut bytes = name.bytes();
        if !bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
            || !bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            || !(name.starts_with("kbc_host_") || name.starts_with("kbc_export_"))
            || !names.insert(name)
        {
            return Err(KbcError(format!(
                "unsupported or duplicate AOT native symbol {name:?}"
            )));
        }
        if signature.argument_types.len() > 8
            || signature.argument_types.iter().any(|ty| *ty != 7)
            || signature.return_types.as_slice() != [7]
        {
            return Err(KbcError(format!(
                "AOT native symbol {name:?} requires at most eight u64 arguments and one u64 result"
            )));
        }
    }
    Ok(())
}

fn c_u64_parameters(count: usize, named: bool) -> String {
    if count == 0 {
        return "void".into();
    }
    (0..count)
        .map(|index| {
            if named {
                format!("uint64_t arg{index}")
            } else {
                "uint64_t".into()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn emit_rodata(output: &mut String, bytes: &[u8]) {
    writeln!(
        output,
        "_Alignas(32) static const uint8_t kbc_rodata[{}] = {{",
        bytes.len().max(1)
    )
    .unwrap();
    if bytes.is_empty() {
        output.push_str("    0\n");
    } else {
        for (index, byte) in bytes.iter().enumerate() {
            if index % 16 == 0 {
                output.push_str("    ");
            }
            write!(output, "0x{byte:02X}, ").unwrap();
            if index % 16 == 15 || index + 1 == bytes.len() {
                output.push('\n');
            }
        }
    }
    output.push_str("};\n\n");
}

fn emit_globals(output: &mut String, bytes: &[u8]) {
    writeln!(
        output,
        "_Alignas(32) static uint8_t kbc_globals[{}] = {{",
        bytes.len().max(1)
    )
    .unwrap();
    let mut emitted = false;
    for (index, byte) in bytes.iter().enumerate().filter(|(_, byte)| **byte != 0) {
        writeln!(output, "    [{index}] = 0x{byte:02X},").unwrap();
        emitted = true;
    }
    if !emitted {
        output.push_str("    0\n");
    }
    output.push_str("};\n\n");
}

fn emit_tls(output: &mut String, bytes: &[u8]) {
    writeln!(
        output,
        "_Alignas(32) static _Thread_local uint8_t kbc_tls[{}] = {{",
        bytes.len().max(1)
    )
    .unwrap();
    if bytes.is_empty() {
        output.push_str("    0\n");
    } else {
        for (index, byte) in bytes.iter().enumerate().filter(|(_, byte)| **byte != 0) {
            writeln!(output, "    [{index}] = 0x{byte:02X},").unwrap();
        }
        if bytes.iter().all(|byte| *byte == 0) {
            output.push_str("    0\n");
        }
    }
    output.push_str("};\n\n");
}

fn emit_function(
    output: &mut String,
    module: &Module,
    function_index: usize,
    function: &Function,
    cpu: AotCpu,
) -> Result<(), KbcError> {
    let start = function.code_word_offset;
    let end = start + function.instruction_count;
    let words = &module.program.code[start..end];

    writeln!(
        output,
        "static inline bool kbc_fn{function_index}(uint64_t r[16], uint8_t vr[16][32], kbc_exception **pending) {{\n\
             \x20   const uint64_t entry_sp = r[15];"
    )
    .unwrap();
    let signature = &module.program.signatures[function.signature_index];
    for register in v128_vector_registers(&signature.argument_types, 8) {
        writeln!(output, "    memset(vr[{register}] + 16u, 0, 16u);").unwrap();
    }
    for (pc, word) in words.iter().enumerate() {
        if (*word >> 24) as u8 == 0x07 {
            writeln!(
                output,
                "    uint64_t kbc_call_{pc}[16];\n\
                     \x20   uint8_t kbc_call_vr_{pc}[16][32];"
            )
            .unwrap();
        }
    }
    output.push_str("    (void)vr;\n    (void)entry_sp;\n    (void)pending;\n    goto kbc_L0;\n");

    for (pc, word) in words.iter().copied().enumerate() {
        writeln!(output, "kbc_L{pc}: ;").unwrap();
        emit_instruction(output, module, function, function_index, pc, word, cpu)?;
    }
    output.push_str("}\n\n");
    Ok(())
}

fn emit_exception_dispatch(
    output: &mut String,
    module: &Module,
    function_index: usize,
    pc: usize,
    indent: &str,
) -> Result<(), KbcError> {
    writeln!(
        output,
        "{indent}if (*pending == NULL) kbc_fail(\"missing pending KBC exception\");"
    )
    .unwrap();

    let mut region_index = module
        .program
        .eh_regions
        .iter()
        .enumerate()
        .filter(|(_, region)| {
            region.function_index == function_index
                && region.start_word <= pc
                && pc < region.end_word
        })
        .max_by_key(|(_, region)| region.depth)
        .map(|(index, _)| index);

    while let Some(index) = region_index {
        let region = &module.program.eh_regions[index];
        for clause in &module.program.eh_clauses
            [region.clause_start..region.clause_start + region.clause_count]
        {
            let condition = match clause.kind {
                0 | 1 => format!("(*pending)->tag == {}u", clause.tag_index),
                2 | 3 => "true".to_owned(),
                _ => return Err(KbcError("invalid exception clause kind".into())),
            };
            writeln!(output, "{indent}if ({condition}) {{").unwrap();
            writeln!(
                output,
                "{indent}    memset(r, 0, 10u * sizeof(uint64_t));\n\
                 {indent}    memset(vr, 0, 10u * 32u);\n\
                 {indent}    memset(vr[14], 0, 32u);"
            )
            .unwrap();
            if matches!(clause.kind, 0 | 1) {
                let tag = &module.program.tags[clause.tag_index as usize];
                let signature = &module.program.signatures[tag.signature_index];
                let gpr_count = signature
                    .argument_types
                    .iter()
                    .filter(|ty| matches!(**ty, 0..=7 | 0x10 | 0x14))
                    .count();
                let vector_count = signature
                    .argument_types
                    .iter()
                    .filter(|ty| matches!(**ty, 8 | 9 | 0x11 | 0x15))
                    .count();
                if gpr_count != 0 {
                    writeln!(
                        output,
                        "{indent}    memcpy(r, (*pending)->gpr_payload, {gpr_count}u * sizeof(uint64_t));"
                    )
                    .unwrap();
                }
                if vector_count != 0 {
                    writeln!(
                        output,
                        "{indent}    memcpy(vr, (*pending)->vector_payload, {vector_count}u * 32u);"
                    )
                    .unwrap();
                }
                for register in v128_vector_registers(&signature.argument_types, 8) {
                    writeln!(output, "{indent}    memset(vr[{register}] + 16u, 0, 16u);").unwrap();
                }
            }
            if matches!(clause.kind, 1 | 3) {
                writeln!(
                    output,
                    "{indent}    r[8] = kbc_exception_register(*pending);"
                )
                .unwrap();
            } else {
                writeln!(output, "{indent}    kbc_exception_release(*pending);").unwrap();
            }
            writeln!(
                output,
                "{indent}    *pending = NULL;\n\
                 {indent}    goto kbc_L{};\n\
                 {indent}}}",
                clause.target_word
            )
            .unwrap();
        }
        region_index = region.parent_index;
    }

    writeln!(output, "{indent}return false;").unwrap();
    Ok(())
}

fn v128_vector_registers(value_types: &[u8], limit: usize) -> Vec<usize> {
    let mut vector_register = 0;
    let mut registers = Vec::new();
    for ty in value_types {
        if matches!(*ty, 8 | 9 | 0x11 | 0x15) {
            if *ty == 0x15 && vector_register < limit {
                registers.push(vector_register);
            }
            vector_register += 1;
        }
    }
    registers
}

fn emit_instruction(
    output: &mut String,
    module: &Module,
    function: &Function,
    function_index: usize,
    pc: usize,
    word: u32,
    cpu: AotCpu,
) -> Result<(), KbcError> {
    let instruction = Instruction::decode(word);
    let opcode = instruction.opcode;
    let vector_bytes = instruction.vector_bytes;
    let word = instruction.canonical_word();
    let rd = instruction.rd();
    let ra = instruction.ra();
    let rb = instruction.rb();
    let next = pc + 1;

    match opcode {
        0x00 => writeln!(output, "    ;").unwrap(),
        0x01 => writeln!(output, "    kbc_trap({}u);", word & 0x000F_FFFF).unwrap(),
        0x02 => {
            let target = branch_target(pc, word & 0x00FF_FFFF, 24, function.instruction_count)?;
            writeln!(output, "    goto kbc_L{target};").unwrap();
        }
        0x03 => {
            let condition = word as u8 & 0xF;
            let target = branch_target(pc, (word >> 4) & 0xFFF, 12, function.instruction_count)?;
            let branch_ra = ((word >> 20) & 0xF) as usize;
            let branch_rb = ((word >> 16) & 0xF) as usize;
            let expression =
                compare_expression(condition, branch_ra, branch_rb).ok_or_else(|| {
                    unsupported(function_index, pc, opcode, "invalid integer comparison")
                })?;
            writeln!(
                output,
                "    if ({expression}) goto kbc_L{target}; else goto kbc_L{next};"
            )
            .unwrap();
        }
        0x06 => {
            let condition = word as u8 & 0x7;
            let type4 = if word & 0x8 == 0 { 8 } else { 9 };
            let target = branch_target(pc, (word >> 4) & 0xFFF, 12, function.instruction_count)?;
            let operator = match condition {
                0 => "==",
                1 => "!=",
                2 => "<",
                3 => ">=",
                4 => "<=",
                5 => ">",
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point branch condition",
                    ));
                }
            };
            let getter = if type4 == 8 {
                "kbc_get_f32"
            } else {
                "kbc_get_f64"
            };
            writeln!(
                output,
                "    if ({getter}(vr, {rd}) {operator} {getter}(vr, {ra})) goto kbc_L{target}; else goto kbc_L{next};"
            )
            .unwrap();
        }
        0x04 | 0x05 => {
            let target = branch_target(pc, word & 0x000F_FFFF, 20, function.instruction_count)?;
            let comparison = if opcode == 0x04 { "==" } else { "!=" };
            writeln!(
                output,
                "    if (r[{rd}] {comparison} 0) goto kbc_L{target}; else goto kbc_L{next};"
            )
            .unwrap();
        }
        0x07 => {
            let target = (word & 0x00FF_FFFF) as usize;
            if target >= module.program.functions.len() {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid direct call",
                ));
            }
            let callee_saved_mask = module.program.functions[target].callee_saved_mask;
            let target_signature =
                &module.program.signatures[module.program.functions[target].signature_index];
            writeln!(
                output,
                "    if ((r[15] & 31u) != 0) kbc_fail(\"stack pointer is not 32-byte aligned at call\");\n\
                     \x20   memset(kbc_call_{pc}, 0, sizeof(kbc_call_{pc}));\n\
                     \x20   memcpy(kbc_call_{pc}, r, 8u * sizeof(uint64_t));\n\
                     \x20   memcpy(kbc_call_{pc} + 10, r + 10, 4u * sizeof(uint64_t));\n\
                     \x20   kbc_call_{pc}[15] = r[15];\n\
                     \x20   memcpy(kbc_call_vr_{pc}, vr, sizeof(kbc_call_vr_{pc}));"
            )
            .unwrap();
            for register in v128_vector_registers(&target_signature.argument_types, 8) {
                writeln!(
                    output,
                    "    memset(kbc_call_vr_{pc}[{register}] + 16u, 0, 16u);"
                )
                .unwrap();
            }
            writeln!(
                output,
                "    if (!kbc_fn{target}(kbc_call_{pc}, kbc_call_vr_{pc}, pending)) {{"
            )
            .unwrap();
            emit_exception_dispatch(output, module, function_index, pc, "        ")?;
            output.push_str("    }\n");
            // The caller's registers remain unchanged until the callee returns.
            for register in 10..=13 {
                if callee_saved_mask & (1 << register) != 0 {
                    writeln!(output, "    kbc_call_{pc}[{register}] = r[{register}];").unwrap();
                }
                if callee_saved_mask & (1 << (register + 16)) != 0 {
                    writeln!(
                        output,
                        "    memcpy(kbc_call_vr_{pc}[{register}], vr[{register}], 32);"
                    )
                    .unwrap();
                }
            }
            writeln!(
                output,
                "    kbc_call_{pc}[15] = r[15];\n\
                     \x20   memcpy(r, kbc_call_{pc}, sizeof(kbc_call_{pc}));\n\
                     \x20   memcpy(vr, kbc_call_vr_{pc}, sizeof(kbc_call_vr_{pc}));\n\
                     \x20   goto kbc_L{next};"
            )
            .unwrap();
        }
        0x09 => {
            let import_index = (word & 0x00FF_FFFF) as usize;
            let import = &module.program.imports[import_index];
            let signature = &module.program.signatures[import.signature_index];
            let arguments = (0..signature.argument_types.len())
                .map(|index| format!("r[{index}]"))
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(
                output,
                "    if ((r[15] & 31u) != 0) kbc_fail(\"stack pointer is not 32-byte aligned at call.ffi\");\n\
                 \x20   fenv_t kbc_fenv_{pc};\n\
                 \x20   if (fegetenv(&kbc_fenv_{pc}) != 0) kbc_fail(\"could not save floating-point environment\");\n\
                 \x20   r[0] = {}({arguments});\n\
                 \x20   if (fesetenv(&kbc_fenv_{pc}) != 0) kbc_fail(\"could not restore floating-point environment\");",
                import.name
            )
            .unwrap();
        }
        0x0A => {
            let signature = &module.program.signatures[function.signature_index];
            for register in v128_vector_registers(&signature.return_types, 2) {
                writeln!(output, "    memset(vr[{register}] + 16u, 0, 16u);").unwrap();
            }
            writeln!(
                output,
                "    if (r[15] != entry_sp) kbc_fail(\"function returned with an unbalanced stack pointer\");\n\
                     \x20   return true;"
            )
            .unwrap();
        }
        0x0B => {
            let condition = word as u8 & 0xF;
            let expression = (if (word >> 8) & 0xF == 4 {
                compare_expression_i32(condition, ra, rb)
            } else {
                compare_expression(condition, ra, rb)
            })
            .ok_or_else(|| unsupported(function_index, pc, opcode, "invalid integer comparison"))?;
            writeln!(output, "    r[{rd}] = (uint64_t)({expression});").unwrap();
        }
        0x0C => {
            let rc = ((word >> 8) & 0xF) as usize;
            writeln!(output, "    r[{rd}] = r[{rc}] != 0 ? r[{ra}] : r[{rb}];").unwrap();
        }
        0x0D => {
            let offset = (word & 0x000F_FFFF) as usize;
            let count = read_rodata_u32(&module.rodata, offset)?;
            let default = read_rodata_u32(&module.rodata, offset + 4)? as usize;
            if default >= function.instruction_count {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid branch-table default",
                ));
            }
            writeln!(output, "    switch (r[{rd}]) {{").unwrap();
            for index in 0..count as usize {
                let target = read_rodata_u32(&module.rodata, offset + 8 + index * 4)? as usize;
                if target >= function.instruction_count {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid branch-table target",
                    ));
                }
                writeln!(output, "    case {index}: goto kbc_L{target};").unwrap();
            }
            writeln!(output, "    default: goto kbc_L{default};\n    }}").unwrap();
        }
        0x0E => {
            return Err(unsupported(
                function_index,
                pc,
                opcode,
                "tail calls are not yet supported",
            ));
        }
        0x10 => writeln!(output, "    r[{rd}] = r[{ra}];").unwrap(),
        0x11 => {
            let immediate = sign_extend((word >> 4) & 0xFFF, 12);
            if rd == 15 {
                writeln!(
                    output,
                    "    r[15] = kbc_addr_add(r[{ra}], ({immediate}LL));\n\
                         \x20   if (r[15] > entry_sp || entry_sp - r[15] > {}u) kbc_fail(\"stack overflow or frame exceeds .funcs metadata\");",
                    function.frame_bytes
                )
                .unwrap();
            } else if word & 0xF == 4 {
                let bits = immediate as u32;
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)r[{ra}] + UINT32_C(0x{bits:08X});"
                )
                .unwrap();
            } else {
                writeln!(
                    output,
                    "    r[{rd}] = r[{ra}] + UINT64_C(0x{:016X});",
                    immediate as u64
                )
                .unwrap();
            }
        }
        0x12..=0x16 => {
            let i32_mode = (word >> 8) & 0xF == 4;
            let expression = if i32_mode {
                match opcode {
                    0x12 => format!("(uint32_t)((uint32_t)r[{ra}] + (uint32_t)r[{rb}])"),
                    0x13 => format!("(uint32_t)((uint32_t)r[{ra}] - (uint32_t)r[{rb}])"),
                    0x14 => format!("(uint32_t)((uint32_t)r[{ra}] * (uint32_t)r[{rb}])"),
                    0x15 => format!(
                        "(uint32_t)(((int64_t)(int32_t)(uint32_t)r[{ra}] * (int64_t)(int32_t)(uint32_t)r[{rb}]) >> 32)"
                    ),
                    0x16 => format!(
                        "(uint32_t)(((uint64_t)(uint32_t)r[{ra}] * (uint64_t)(uint32_t)r[{rb}]) >> 32)"
                    ),
                    _ => unreachable!(),
                }
            } else {
                match opcode {
                    0x12 => format!("r[{ra}] + r[{rb}]"),
                    0x13 => format!("r[{ra}] - r[{rb}]"),
                    0x14 => format!("r[{ra}] * r[{rb}]"),
                    0x15 => format!("kbc_mulh_s64(r[{ra}], r[{rb}])"),
                    0x16 => format!("kbc_mulh_u64(r[{ra}], r[{rb}])"),
                    _ => unreachable!(),
                }
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        0x17..=0x1A => {
            let i32_mode = (word >> 8) & 0xF == 4;
            if i32_mode {
                writeln!(
                    output,
                    "    if ((uint32_t)r[{rb}] == 0) kbc_fail(\"integer division by zero\");"
                )
                .unwrap();
                if opcode == 0x17 {
                    writeln!(
                        output,
                        "    if ((int32_t)(uint32_t)r[{ra}] == INT32_MIN && (int32_t)(uint32_t)r[{rb}] == -1) kbc_fail(\"signed integer division overflow\");"
                    )
                    .unwrap();
                }
            } else if opcode == 0x18 || opcode == 0x1A {
                writeln!(
                    output,
                    "    if (r[{rb}] == 0) kbc_fail(\"integer division by zero\");"
                )
                .unwrap();
            } else {
                writeln!(
                    output,
                    "    if ((int64_t)r[{ra}] == INT64_MIN && (int64_t)r[{rb}] == -1) kbc_fail(\"signed integer division overflow\");"
                )
                .unwrap();
            }
            let expression = if i32_mode {
                match opcode {
                    0x17 => format!(
                        "(uint32_t)((int32_t)(uint32_t)r[{ra}] / (int32_t)(uint32_t)r[{rb}])"
                    ),
                    0x18 => format!("(uint32_t)r[{ra}] / (uint32_t)r[{rb}]"),
                    0x19 => format!(
                        "((int32_t)(uint32_t)r[{ra}] == INT32_MIN && (int32_t)(uint32_t)r[{rb}] == -1) ? 0u : (uint32_t)((int32_t)(uint32_t)r[{ra}] % (int32_t)(uint32_t)r[{rb}])"
                    ),
                    0x1A => format!("(uint32_t)r[{ra}] % (uint32_t)r[{rb}]"),
                    _ => unreachable!(),
                }
            } else {
                match opcode {
                    0x17 => format!("(uint64_t)((int64_t)r[{ra}] / (int64_t)r[{rb}])"),
                    0x18 => format!("r[{ra}] / r[{rb}]"),
                    0x19 => format!("(uint64_t)((int64_t)r[{ra}] % (int64_t)r[{rb}])"),
                    0x1A => format!("r[{ra}] % r[{rb}]"),
                    _ => unreachable!(),
                }
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        0x1B..=0x1D => {
            if (word >> 8) & 0xF == 4 {
                let operator = match opcode {
                    0x1B => "&",
                    0x1C => "|",
                    _ => "^",
                };
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)r[{ra}] {operator} (uint32_t)r[{rb}];"
                )
                .unwrap();
                return Ok(());
            }
            let operator = match opcode {
                0x1B => "&",
                0x1C => "|",
                _ => "^",
            };
            writeln!(output, "    r[{rd}] = r[{ra}] {operator} r[{rb}];").unwrap();
        }
        0x1E if (word >> 8) & 0xF == 4 => {
            writeln!(output, "    r[{rd}] = (uint32_t)~(uint32_t)r[{ra}];").unwrap()
        }
        0x1E => writeln!(output, "    r[{rd}] = ~r[{ra}];").unwrap(),
        0x1F..=0x21 => {
            let i32_mode = (word >> 8) & 0xF == 4;
            let count = if i32_mode {
                format!("((uint32_t)r[{rb}] & 31u)")
            } else {
                format!("(r[{rb}] & 63u)")
            };
            let expression = if i32_mode {
                match opcode {
                    0x1F => format!("(uint32_t)((uint32_t)r[{ra}] << {count})"),
                    0x20 => format!("(uint32_t)r[{ra}] >> {count}"),
                    0x21 => format!("(uint32_t)((int32_t)(uint32_t)r[{ra}] >> {count})"),
                    _ => unreachable!(),
                }
            } else {
                match opcode {
                    0x1F => format!("r[{ra}] << {count}"),
                    0x20 => format!("r[{ra}] >> {count}"),
                    0x21 => format!("(uint64_t)((int64_t)r[{ra}] >> {count})"),
                    _ => unreachable!(),
                }
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        0x22 => {
            if word & 0xF == 4 {
                let shift = ((word >> 4) & 0xFFF) & 31;
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)((uint32_t)r[{ra}] << {shift});"
                )
                .unwrap();
            } else {
                let shift = ((word >> 4) & 0xFFF) & 63;
                writeln!(output, "    r[{rd}] = r[{ra}] << {shift};").unwrap();
            }
        }
        0x23 => {
            let i32_mode = matches!(word & 0xF, 4 | 5);
            let shift = ((word >> 4) & 0xFFF) & if i32_mode { 31 } else { 63 };
            if word & 0xF == 0 {
                writeln!(output, "    r[{rd}] = r[{ra}] >> {shift};").unwrap();
            } else if word & 0xF == 4 {
                writeln!(output, "    r[{rd}] = (uint32_t)r[{ra}] >> {shift};").unwrap();
            } else if word & 0xF == 5 {
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)((int32_t)(uint32_t)r[{ra}] >> {shift});"
                )
                .unwrap();
            } else {
                writeln!(
                    output,
                    "    r[{rd}] = (uint64_t)((int64_t)r[{ra}] >> {shift});"
                )
                .unwrap();
            }
        }
        0x24 => {
            let i32_mode = matches!(word & 0xF, 4 | 5 | 6);
            let immediate = sign_extend((word >> 4) & 0xFFF, 12) as u64;
            let operator = match word & 0xF {
                0 => "&",
                1 => "|",
                2 => "^",
                4 => "&",
                5 => "|",
                6 => "^",
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid immediate ALU op",
                    ));
                }
            };
            if i32_mode {
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)r[{ra}] {operator} (uint32_t)UINT64_C(0x{immediate:016X});"
                )
                .unwrap();
            } else {
                writeln!(
                    output,
                    "    r[{rd}] = r[{ra}] {operator} UINT64_C(0x{immediate:016X});"
                )
                .unwrap();
            }
        }
        0x25 => {
            let i32_mode = (word >> 8) & 0xF == 4;
            let operation = match (word & 0xFF, i32_mode) {
                (0, false) => "kbc_clz64",
                (1, false) => "kbc_ctz64",
                (2, false) => "kbc_popcnt64",
                (0, true) => "kbc_clz32",
                (1, true) => "kbc_ctz32",
                (2, true) => "kbc_popcnt32",
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid bit-count op",
                    ));
                }
            };
            if i32_mode {
                writeln!(output, "    r[{rd}] = {operation}((uint32_t)r[{ra}]);").unwrap();
            } else {
                writeln!(output, "    r[{rd}] = {operation}(r[{ra}]);").unwrap();
            }
        }
        0x26 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let is_signed = word & 1 == 0;
            let cast = match (type4, is_signed) {
                (0 | 1, true) => "int8_t",
                (0 | 1, false) => "uint8_t",
                (2 | 3, true) => "int16_t",
                (2 | 3, false) => "uint16_t",
                (4 | 5, true) => "int32_t",
                (4 | 5, false) => "uint32_t",
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid extension type",
                    ));
                }
            };
            let expression = if is_signed {
                format!("(uint64_t)(int64_t)({cast})r[{ra}]")
            } else {
                format!("(uint64_t)({cast})r[{ra}]")
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        0x27 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = match type4 {
                4 | 8 => 4,
                6 | 9 => 8,
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid bitcast type",
                    ));
                }
            };
            if word & 1 == 0 {
                writeln!(output, "    memcpy(vr[{rd}], &r[{ra}], {width}u);").unwrap();
            } else {
                writeln!(output, "    r[{rd}] = 0;").unwrap();
                writeln!(output, "    memcpy(&r[{rd}], vr[{ra}], {width}u);").unwrap();
            }
        }
        0x28 | 0x29 => {
            let displacement = sign_extend((word >> 4) & 0xFFF, 12);
            let (width, is_signed) = memory_type((word & 0xF) as u8).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid scalar memory type")
            })?;
            writeln!(
                output,
                "    uint64_t kbc_addr_{pc} = kbc_addr_add(r[{ra}], ({displacement}LL));"
            )
            .unwrap();
            if opcode == 0x28 {
                writeln!(
                    output,
                    "    r[{rd}] = kbc_load(kbc_addr_{pc}, {width}u, {is_signed});"
                )
                .unwrap();
            } else {
                writeln!(output, "    kbc_store(kbc_addr_{pc}, {width}u, r[{rd}]);").unwrap();
            }
        }
        0x2A => {
            let offset = (word & 0x000F_FFFF) as usize;
            let bytes = module.rodata.get(offset..offset + 8).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "constant is out of bounds")
            })?;
            let value = u64::from_le_bytes(bytes.try_into().expect("8-byte slice"));
            writeln!(output, "    r[{rd}] = UINT64_C(0x{value:016X});").unwrap();
        }
        0x2B => {
            let displacement = sign_extend((word >> 4) & 0xFFF, 12);
            writeln!(
                output,
                "    r[{rd}] = kbc_addr_add(r[{ra}], ({displacement}LL));"
            )
            .unwrap();
        }
        0x2C..=0x2F => {
            crate::aot_x86::emit_vector_instruction(
                output,
                function_index,
                pc,
                word,
                vector_bytes,
            )?;
        }
        0x30 => {
            let offset = (word & 0x000F_FFFF) as usize;
            let bytes = module
                .rodata
                .get(offset..offset + vector_bytes)
                .ok_or_else(|| {
                    unsupported(
                        function_index,
                        pc,
                        opcode,
                        "vector constant is out of bounds",
                    )
                })?;
            let _ = bytes;
            writeln!(
                output,
                "    memcpy(vr[{rd}], kbc_rodata + {offset}u, {vector_bytes}u);\n\
                 \x20   memset(vr[{rd}] + {vector_bytes}u, 0, {}u);",
                32 - vector_bytes
            )
            .unwrap();
        }
        0x31 | 0x32 => {
            let displacement = sign_extend((word >> 4) & 0xFFF, 12);
            let type4 = (word & 0xF) as u8;
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid masked vector memory type",
                )
            })?;
            writeln!(
                output,
                "    uint64_t kbc_addr_{pc} = kbc_addr_add(r[{ra}], ({displacement}LL));"
            )
            .unwrap();
            let fast_masked = cpu == AotCpu::Arm64 && width == 4;
            if fast_masked {
                crate::aot_arm64::emit_masked_i32_fastpath(output, pc, opcode, rd, vector_bytes);
            }
            writeln!(
                output,
                "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
                     \x20       const unsigned kbc_offset_{pc} = kbc_lane_{pc} * {width}u;",
                vector_bytes / width
            )
            .unwrap();
            if opcode == 0x31 {
                writeln!(
                    output,
                    "        if (vr[14][kbc_offset_{pc}] == 0) {{\n\
                         \x20           memset(vr[{rd}] + kbc_offset_{pc}, 0, {width}u);\n\
                         \x20       }} else {{\n\
                         \x20           const uint64_t kbc_lane_addr_{pc} = kbc_addr_add(kbc_addr_{pc}, (int64_t)kbc_offset_{pc});\n\
                         \x20           memcpy(vr[{rd}] + kbc_offset_{pc}, kbc_read_ptr(kbc_lane_addr_{pc}, {width}u), {width}u);\n\
                         \x20       }}"
                )
                .unwrap();
            } else {
                writeln!(
                    output,
                    "        if (vr[14][kbc_offset_{pc}] != 0) {{\n\
                         \x20           const uint64_t kbc_lane_addr_{pc} = kbc_addr_add(kbc_addr_{pc}, (int64_t)kbc_offset_{pc});\n\
                         \x20           memcpy(kbc_write_ptr(kbc_lane_addr_{pc}, {width}u), vr[{rd}] + kbc_offset_{pc}, {width}u);\n\
                         \x20       }}"
                )
                .unwrap();
            }
            output.push_str("    }\n");
            if fast_masked {
                output.push_str("    }\n");
            }
            if opcode == 0x31 && vector_bytes == 16 {
                writeln!(output, "    memset(vr[{rd}] + 16u, 0, 16u);").unwrap();
            }
        }
        0x38..=0x3B => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let operator = match opcode {
                0x38 => "+",
                0x39 => "-",
                0x3A => "*",
                _ => "/",
            };
            if type4 == 12 {
                writeln!(
                    output,
                    "    kbc_set_r_f32(r, {rd}, kbc_get_r_f32(r, {ra}) {operator} kbc_get_r_f32(r, {rb}));"
                )
                .unwrap();
            } else {
                match type4 {
                8 => writeln!(
                    output,
                    "    kbc_set_f32(vr, {rd}, kbc_get_f32(vr, {ra}) {operator} kbc_get_f32(vr, {rb}));"
                )
                .unwrap(),
                9 => writeln!(
                    output,
                    "    kbc_set_f64(vr, {rd}, kbc_get_f64(vr, {ra}) {operator} kbc_get_f64(vr, {rb}));"
                )
                .unwrap(),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point type",
                    ));
                }
                }
            }
        }
        0x3C => {
            let type4 = ((word >> 4) & 0xF) as u8;
            let rc = ((word >> 8) & 0xF) as usize;
            let (get, set, fma, gpr) = match type4 {
                8 => ("kbc_get_f32", "kbc_set_f32", "fmaf", false),
                9 => ("kbc_get_f64", "kbc_set_f64", "fma", false),
                12 => ("kbc_get_r_f32", "kbc_set_r_f32", "fmaf", true),
                _ => {
                    return Err(unsupported(function_index, pc, opcode, "invalid FMA type"));
                }
            };
            let args = if gpr { "r" } else { "vr" };
            let mut a = format!("{get}({args}, {ra})");
            let b = format!("{get}({args}, {rb})");
            let mut c = format!("{get}({args}, {rc})");
            match word & 0x3 {
                0 => {}
                1 => c = format!("-{c}"),
                2 => a = format!("-{a}"),
                3 => {
                    a = format!("-{a}");
                    c = format!("-{c}");
                }
                _ => unreachable!(),
            }
            writeln!(output, "    {set}({args}, {rd}, {fma}({a}, {b}, {c}));").unwrap();
        }
        0x3D | 0x3E => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let negate = opcode == 0x3E && word & 1 != 0;
            match type4 {
                12 => {
                    let expression = match (opcode, negate) {
                        (0x3D, _) => format!("sqrtf(kbc_get_r_f32(r, {ra}))"),
                        (0x3E, true) => format!("-kbc_get_r_f32(r, {ra})"),
                        _ => format!("fabsf(kbc_get_r_f32(r, {ra}))"),
                    };
                    writeln!(output, "    kbc_set_r_f32(r, {rd}, {expression});").unwrap();
                }
                8 => {
                    let expression = match (opcode, negate) {
                        (0x3D, _) => format!("sqrtf(kbc_get_f32(vr, {ra}))"),
                        (0x3E, true) => format!("-kbc_get_f32(vr, {ra})"),
                        _ => format!("fabsf(kbc_get_f32(vr, {ra}))"),
                    };
                    writeln!(output, "    kbc_set_f32(vr, {rd}, {expression});").unwrap();
                }
                9 => {
                    let expression = match (opcode, negate) {
                        (0x3D, _) => format!("sqrt(kbc_get_f64(vr, {ra}))"),
                        (0x3E, true) => format!("-kbc_get_f64(vr, {ra})"),
                        _ => format!("fabs(kbc_get_f64(vr, {ra}))"),
                    };
                    writeln!(output, "    kbc_set_f64(vr, {rd}, {expression});").unwrap();
                }
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point type",
                    ));
                }
            }
        }
        0x3F..=0x41 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            if type4 == 12 {
                let operation = match opcode {
                    0x3F => "copysignf",
                    0x40 => "kbc_min_f32",
                    _ => "kbc_max_f32",
                };
                writeln!(
                    output,
                    "    kbc_set_r_f32(r, {rd}, {operation}(kbc_get_r_f32(r, {ra}), kbc_get_r_f32(r, {rb})));"
                )
                .unwrap();
                return Ok(());
            }
            let (get, set, operation) = match (type4, opcode) {
                (8, 0x3F) => ("kbc_get_f32", "kbc_set_f32", "copysignf"),
                (9, 0x3F) => ("kbc_get_f64", "kbc_set_f64", "copysign"),
                (8, 0x40) => ("kbc_get_f32", "kbc_set_f32", "kbc_min_f32"),
                (9, 0x40) => ("kbc_get_f64", "kbc_set_f64", "kbc_min_f64"),
                (8, 0x41) => ("kbc_get_f32", "kbc_set_f32", "kbc_max_f32"),
                (9, 0x41) => ("kbc_get_f64", "kbc_set_f64", "kbc_max_f64"),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point type",
                    ));
                }
            };
            writeln!(
                output,
                "    {set}(vr, {rd}, {operation}({get}(vr, {ra}), {get}(vr, {rb})));"
            )
            .unwrap();
        }
        0x42 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let mode = word & 0x3;
            if type4 == 12 {
                let round = match mode {
                    0 => "floorf",
                    1 => "ceilf",
                    2 => "truncf",
                    _ => "nearbyintf",
                };
                writeln!(
                    output,
                    "    kbc_set_r_f32(r, {rd}, {round}(kbc_get_r_f32(r, {ra})));"
                )
                .unwrap();
                return Ok(());
            }
            let (get, set, round) = match (type4, mode) {
                (8, 0) => ("kbc_get_f32", "kbc_set_f32", "floorf"),
                (8, 1) => ("kbc_get_f32", "kbc_set_f32", "ceilf"),
                (8, 2) => ("kbc_get_f32", "kbc_set_f32", "truncf"),
                (8, 3) => ("kbc_get_f32", "kbc_set_f32", "nearbyintf"),
                (9, 0) => ("kbc_get_f64", "kbc_set_f64", "floor"),
                (9, 1) => ("kbc_get_f64", "kbc_set_f64", "ceil"),
                (9, 2) => ("kbc_get_f64", "kbc_set_f64", "trunc"),
                (9, 3) => ("kbc_get_f64", "kbc_set_f64", "nearbyint"),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point rounding mode",
                    ));
                }
            };
            writeln!(output, "    {set}(vr, {rd}, {round}({get}(vr, {ra})));").unwrap();
        }
        0x43 => {
            let condition = word as u8 & 0xF;
            let type4 = ((word >> 8) & 0xF) as u8;
            if type4 == 12 {
                let operator = match condition {
                    0 => "==",
                    1 => "!=",
                    2 => "<",
                    3 => ">=",
                    4 => "<=",
                    5 => ">",
                    _ => {
                        return Err(unsupported(
                            function_index,
                            pc,
                            opcode,
                            "invalid floating-point comparison",
                        ));
                    }
                };
                writeln!(
                    output,
                    "    r[{rd}] = (uint64_t)(kbc_get_r_f32(r, {ra}) {operator} kbc_get_r_f32(r, {rb}));"
                )
                .unwrap();
                return Ok(());
            }
            let operator = match (type4, condition) {
                (8 | 9, 0) => "==",
                (8 | 9, 1) => "!=",
                (8 | 9, 2) => "<",
                (8 | 9, 3) => ">=",
                (8 | 9, 4) => "<=",
                (8 | 9, 5) => ">",
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point comparison",
                    ));
                }
            };
            let getter = if type4 == 8 {
                "kbc_get_f32"
            } else {
                "kbc_get_f64"
            };
            writeln!(
                output,
                "    r[{rd}] = (uint64_t)({getter}(vr, {ra}) {operator} {getter}(vr, {rb}));"
            )
            .unwrap();
        }
        0x44 => {
            let rc = ((word >> 8) & 0xF) as usize;
            let type4 = ((word >> 4) & 0xF) as u8;
            if type4 == 12 {
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)r[r[{rc}] != 0 ? {ra} : {rb}];"
                )
                .unwrap();
                return Ok(());
            }
            let width = match type4 {
                8 => 4,
                9 => 8,
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid fselect type",
                    ));
                }
            };
            writeln!(
                output,
                "    memcpy(vr[{rd}], vr[r[{rc}] != 0 ? {ra} : {rb}], {width}u);"
            )
            .unwrap();
        }
        0x45 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let flags = word as u8;
            let source = match (flags >> 1) & 0x3 {
                0 if flags & 1 == 0 => format!("(int64_t)r[{ra}]"),
                0 => format!("r[{ra}]"),
                1 if flags & 1 == 0 => format!("(int32_t)r[{ra}]"),
                1 => format!("(uint32_t)r[{ra}]"),
                2 if flags & 1 == 0 => format!("(int16_t)r[{ra}]"),
                2 => format!("(uint16_t)r[{ra}]"),
                3 if flags & 1 == 0 => format!("(int8_t)r[{ra}]"),
                _ => format!("(uint8_t)r[{ra}]"),
            };
            match type4 {
                8 => writeln!(output, "    kbc_set_f32(vr, {rd}, (float)({source}));").unwrap(),
                9 => writeln!(output, "    kbc_set_f64(vr, {rd}, (double)({source}));").unwrap(),
                12 => writeln!(output, "    kbc_set_r_f32(r, {rd}, (float)({source}));").unwrap(),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid integer-to-float target",
                    ));
                }
            }
        }
        0x46 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let flags = word as u8;
            let source = match type4 {
                8 => format!("(double)kbc_get_f32(vr, {ra})"),
                9 => format!("kbc_get_f64(vr, {ra})"),
                12 => format!("(double)kbc_get_r_f32(r, {ra})"),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid float-to-integer source",
                    ));
                }
            };
            let width = match (flags >> 1) & 0x3 {
                0 => 64,
                1 => 32,
                2 => 16,
                _ => 8,
            };
            let is_signed = flags & 1 == 0;
            if type4 == 12 && width == 32 {
                writeln!(
                    output,
                    "    r[{rd}] = (uint32_t)kbc_f2i_sat({source}, {width}u, {is_signed});"
                )
                .unwrap();
            } else {
                writeln!(
                    output,
                    "    r[{rd}] = kbc_f2i_sat({source}, {width}u, {is_signed});"
                )
                .unwrap();
            }
        }
        0x47 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            match (type4, word as u8) {
                (12, 0) => writeln!(
                    output,
                    "    kbc_set_r_f32(r, {rd}, (float)kbc_get_f64(vr, {ra}));"
                )
                .unwrap(),
                (9, 1) => writeln!(
                    output,
                    "    kbc_set_f64(vr, {rd}, (double)kbc_get_r_f32(r, {ra}));"
                )
                .unwrap(),
                (8, 0) => writeln!(
                    output,
                    "    kbc_set_f32(vr, {rd}, (float)kbc_get_f64(vr, {ra}));"
                )
                .unwrap(),
                (9, 0) => writeln!(
                    output,
                    "    kbc_set_f64(vr, {rd}, (double)kbc_get_f32(vr, {ra}));"
                )
                .unwrap(),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid floating-point conversion type",
                    ));
                }
            }
        }
        0x48 => writeln!(output, "    ;").unwrap(),
        0x49 => {
            let width = match (word >> 8) & 0xF {
                4 | 5 => 4,
                6 | 7 => 8,
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid byte-swap width",
                    ));
                }
            };
            writeln!(output, "    r[{rd}] = kbc_bswap(r[{ra}], {width}u);").unwrap();
        }
        0x4A | 0x4B => {
            if (word >> 8) & 0xF == 4 {
                let rotate = if opcode == 0x4A {
                    format!(
                        "((kbc_i32_value_{pc} << kbc_i32_shift_{pc}) | (kbc_i32_value_{pc} >> ((32u - kbc_i32_shift_{pc}) & 31u)))"
                    )
                } else {
                    format!(
                        "((kbc_i32_value_{pc} >> kbc_i32_shift_{pc}) | (kbc_i32_value_{pc} << ((32u - kbc_i32_shift_{pc}) & 31u)))"
                    )
                };
                writeln!(
                    output,
                    "    const uint32_t kbc_i32_value_{pc} = (uint32_t)r[{ra}];\n\
                     \x20   const uint32_t kbc_i32_shift_{pc} = (uint32_t)r[{rb}] & 31u;\n\
                     \x20   r[{rd}] = (uint32_t)(kbc_i32_shift_{pc} == 0 ? kbc_i32_value_{pc} : {rotate});"
                )
                .unwrap();
            } else {
                writeln!(
                    output,
                    "    uint64_t kbc_shift_{pc} = r[{rb}] & 63u;\n\
                         \x20   r[{rd}] = kbc_shift_{pc} == 0 ? r[{ra}] : {};",
                    if opcode == 0x4A {
                        format!("(r[{ra}] << kbc_shift_{pc}) | (r[{ra}] >> (64u - kbc_shift_{pc}))")
                    } else {
                        format!("(r[{ra}] >> kbc_shift_{pc}) | (r[{ra}] << (64u - kbc_shift_{pc}))")
                    }
                )
                .unwrap();
            }
        }
        0x4C..=0x6F | 0x80 | 0x82 | 0x84 | 0x86 => {
            if cpu != AotCpu::Arm64
                || !crate::aot_arm64::emit_vector_instruction(
                    output,
                    pc,
                    instruction,
                    arm64_add_in_vector_chain(module, function, pc, instruction),
                )?
            {
                crate::aot_x86::emit_vector_instruction(
                    output,
                    function_index,
                    pc,
                    word,
                    vector_bytes,
                )?;
            }
        }
        0x70 | 0x71 => {
            let scale = word & 0x3;
            let type4 = ((word >> 8) & 0xF) as u8;
            let (width, is_signed) = memory_type(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid indexed memory type")
            })?;
            writeln!(
                output,
                "    uint64_t kbc_addr_{pc} = kbc_addr_index(r[{ra}], r[{rb}], {scale}u);"
            )
            .unwrap();
            if opcode == 0x70 {
                writeln!(
                    output,
                    "    r[{rd}] = kbc_load(kbc_addr_{pc}, {width}u, {is_signed});"
                )
                .unwrap();
            } else {
                writeln!(output, "    kbc_store(kbc_addr_{pc}, {width}u, r[{rd}]);").unwrap();
            }
        }
        0x72 => {
            let offset = (word & 0x000F_FFFF) as usize;
            writeln!(
                output,
                "    r[{rd}] = (uint64_t)(uintptr_t)(kbc_globals + {offset}u);"
            )
            .unwrap();
        }
        0x73 => {
            let target = (word & 0x000F_FFFF) as usize;
            if target >= module.program.functions.len() {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid function address",
                ));
            }
            writeln!(output, "    r[{rd}] = UINT64_C({target});").unwrap();
        }
        0x74 => {
            let offset = word & 0x000F_FFFF;
            writeln!(
                output,
                "    r[{rd}] = (uint64_t)(uintptr_t)(kbc_tls + {offset}u);"
            )
            .unwrap();
        }
        0x75 => {
            let rc = ((word >> 8) & 0xF) as usize;
            let operation = word & 0x3;
            let is_signed = word & 0x4 != 0;
            let width32 = word & 0x8 != 0;
            writeln!(
                output,
                "    kbc_alu_result kbc_alu_{pc} = kbc_alu_ovf(r[{ra}], r[{rb}], {operation}u, {is_signed}, {width32});\n\
                     \x20   r[{rd}] = kbc_alu_{pc}.value;\n\
                     \x20   r[{rc}] = (uint64_t)kbc_alu_{pc}.overflow;"
            )
            .unwrap();
        }
        0x76 => {
            let condition = word as u8 & 0xF;
            let expression = compare_expression(condition, rd, ra).ok_or_else(|| {
                unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid conditional trap comparison",
                )
            })?;
            let code = (word >> 4) & 0xFFF;
            writeln!(output, "    if ({expression}) kbc_trap({code}u);").unwrap();
        }
        0x77 => {
            let tag_index = word & 0x000F_FFFF;
            writeln!(
                output,
                "    if (*pending != NULL) kbc_fail(\"nested pending KBC exception\");\n\
                     \x20   *pending = kbc_exception_create({tag_index}u, r, vr);"
            )
            .unwrap();
            let tag = &module.program.tags[tag_index as usize];
            let signature = &module.program.signatures[tag.signature_index];
            for register in v128_vector_registers(&signature.argument_types, 8) {
                writeln!(
                    output,
                    "    memset((*pending)->vector_payload[{register}] + 16u, 0, 16u);"
                )
                .unwrap();
            }
            emit_exception_dispatch(output, module, function_index, pc, "    ")?;
        }
        0x78 => {
            writeln!(
                output,
                "    if (*pending != NULL) kbc_fail(\"nested pending KBC exception\");\n\
                     \x20   *pending = kbc_exception_take(r[{ra}]);"
            )
            .unwrap();
            emit_exception_dispatch(output, module, function_index, pc, "    ")?;
        }
        0x79 => {
            writeln!(
                output,
                "    if (r[{ra}] != 0) kbc_exception_release(kbc_exception_take(r[{ra}]));"
            )
            .unwrap();
        }
        0x7A => crate::aot_x86::emit_pause(output),
        0x7B | 0x7C => writeln!(
            output,
            "    r[{rd}] = {}(r[{ra}], r[{rb}]);",
            if opcode == 0x7B {
                "kbc_pext"
            } else {
                "kbc_pdep"
            }
        )
        .unwrap(),
        0x7D => {
            let type4 = ((word >> 8) & 0xF) as u8;
            if type4 > 7 {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid crc32c width",
                ));
            }
            let width = 1u32 << (type4 >> 1);
            writeln!(
                output,
                "    r[{rd}] = (uint64_t)kbc_crc32c((uint32_t)r[{ra}], r[{rb}], {width}u);"
            )
            .unwrap();
        }
        _ => {
            return Err(unsupported(
                function_index,
                pc,
                opcode,
                "instruction has no C lowering",
            ));
        }
    }

    if !matches!(
        opcode,
        0x02 | 0x03 | 0x04 | 0x05 | 0x06 | 0x07 | 0x0A | 0x0D | 0x01 | 0x77 | 0x78
    ) {
        writeln!(output, "    goto kbc_L{};", pc + 1).unwrap();
    }
    Ok(())
}

fn arm64_add_in_vector_chain(
    module: &Module,
    function: &Function,
    pc: usize,
    instruction: Instruction,
) -> bool {
    if instruction.opcode != 0x4D || !matches!(instruction.type4(), 4 | 5) {
        return false;
    }
    let start = function.code_word_offset;
    let words = &module.program.code[start..start + function.instruction_count];
    let previous = pc
        .checked_sub(1)
        .map(|index| Instruction::decode(words[index]));
    let next = words.get(pc + 1).copied().map(Instruction::decode);
    // Keep dependent NEON operations together without changing isolated adds.
    previous.is_some_and(|op| {
        matches!(op.opcode, 0x31 | 0x54 | 0x5E | 0x62 | 0x63)
            && op.vector_bytes == instruction.vector_bytes
            && (op.rd() == instruction.ra() || op.rd() == instruction.rb())
    }) || next.is_some_and(|op| {
        op.vector_bytes == instruction.vector_bytes
            && match op.opcode {
                0x32 => op.rd() == instruction.rd(),
                0x54 => {
                    op.ra() == instruction.rd() || (op.flags() != 3 && op.rb() == instruction.rd())
                }
                0x5E | 0x62 | 0x63 => op.ra() == instruction.rd() || op.rb() == instruction.rd(),
                _ => false,
            }
    })
}

pub(crate) fn vector_width(type4: u8) -> Option<usize> {
    Some(match type4 {
        0 | 1 => 1,
        2 | 3 => 2,
        4 | 5 | 8 => 4,
        6 | 7 | 9 => 8,
        _ => return None,
    })
}

fn read_rodata_u32(bytes: &[u8], offset: usize) -> Result<u32, KbcError> {
    let value = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| KbcError("AOT branch table is out of bounds".into()))?;
    Ok(u32::from_le_bytes(value.try_into().expect("4-byte slice")))
}

fn branch_target(
    pc: usize,
    immediate: u32,
    bits: u32,
    instruction_count: usize,
) -> Result<usize, KbcError> {
    let target = pc as i64 + 1 + sign_extend(immediate, bits);
    if target < 0 || target >= instruction_count as i64 {
        return Err(KbcError(format!(
            "AOT branch target is out of bounds at instruction {pc}"
        )));
    }
    Ok(target as usize)
}

pub(crate) fn sign_extend(value: u32, bits: u32) -> i64 {
    ((value << (32 - bits)) as i32 >> (32 - bits)) as i64
}

fn compare_expression(condition: u8, ra: usize, rb: usize) -> Option<String> {
    let (operator, signed) = match condition {
        0 => ("==", false),
        1 => ("!=", false),
        2 => ("<", true),
        3 => (">=", true),
        4 => ("<=", true),
        5 => (">", true),
        6 => ("<", false),
        7 => (">=", false),
        8 => ("<=", false),
        9 => (">", false),
        _ => return None,
    };
    if signed {
        Some(format!("(int64_t)r[{ra}] {operator} (int64_t)r[{rb}]"))
    } else {
        Some(format!("r[{ra}] {operator} r[{rb}]"))
    }
}

fn compare_expression_i32(condition: u8, ra: usize, rb: usize) -> Option<String> {
    let (operator, signed) = match condition {
        0 => ("==", false),
        1 => ("!=", false),
        2 => ("<", true),
        3 => (">=", true),
        4 => ("<=", true),
        5 => (">", true),
        6 => ("<", false),
        7 => (">=", false),
        8 => ("<=", false),
        9 => (">", false),
        _ => return None,
    };
    if signed {
        Some(format!(
            "(int32_t)(uint32_t)r[{ra}] {operator} (int32_t)(uint32_t)r[{rb}]"
        ))
    } else {
        Some(format!("(uint32_t)r[{ra}] {operator} (uint32_t)r[{rb}]"))
    }
}

fn memory_type(type4: u8) -> Option<(usize, bool)> {
    Some(match type4 {
        0 => (1, true),
        1 => (1, false),
        2 => (2, true),
        3 => (2, false),
        4 => (4, true),
        5 => (4, false),
        6 => (8, true),
        7 => (8, false),
        _ => return None,
    })
}

pub(crate) fn unsupported(function: usize, pc: usize, opcode: u8, detail: &str) -> KbcError {
    KbcError(format!(
        "AOT C backend does not support {detail} (function {function}, instruction {pc}, opcode 0x{opcode:02X})"
    ))
}

#[cfg(all(
    test,
    not(any(
        target_arch = "x86_64",
        target_arch = "x86",
        all(target_arch = "aarch64", target_os = "macos")
    ))
))]
mod tests {
    use super::*;

    #[test]
    fn auto_rejects_unsupported_host_but_explicit_targets_remain_available() {
        let bytes = crate::assemble(
            ".sig main_sig () -> (u64)\n.entry main\n.func main main_sig\n  ret\n.end\n",
        )
        .unwrap();
        let module = Module::parse(&bytes).unwrap();
        assert_eq!(AotCpu::Auto.name(), "unsupported");
        assert!(
            generate_c_for(&module, AotCpu::Auto)
                .unwrap_err()
                .0
                .contains("select an explicit target")
        );
        assert!(generate_c_for(&module, AotCpu::Avx2).is_ok());
    }
}
