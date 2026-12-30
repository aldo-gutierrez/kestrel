use std::fmt::Write as _;

use crate::{Function, KbcError, Module};

const STACK_SIZE: usize = 1024 * 1024;

pub fn generate_c(module: &Module) -> Result<String, KbcError> {
    let entry_func = module
        .entry_func
        .ok_or_else(|| KbcError("AOT requires an entry function".into()))?;
    let signature = module
        .entry_signature()
        .expect("entry function was verified");
    if !signature.argument_types.is_empty()
        || signature.return_types.len() != 1
        || !matches!(signature.return_types[0], 0..=7 | 0x10)
    {
        return Err(KbcError(
            "AOT currently requires a no-argument entry returning one integer".into(),
        ));
    }
    if !module.imports.is_empty() {
        return Err(KbcError(
            "AOT currently does not support imported functions".into(),
        ));
    }
    if module.has_relocations {
        return Err(KbcError(
            "AOT currently does not support modules with relocations".into(),
        ));
    }
    if module.tags.iter().any(|tag| tag.imported) {
        return Err(KbcError(
            "AOT currently does not support imported exception tags".into(),
        ));
    }

    let mut output = String::new();
    output.push_str(
        "#include <immintrin.h>\n\
         #include <inttypes.h>\n\
         #include <math.h>\n\
         #include <stdbool.h>\n\
         #include <stdint.h>\n\
         #include <stdio.h>\n\
         #include <stdlib.h>\n\
         #include <string.h>\n\n",
    );
    output.push_str(
        "#if !defined(__x86_64__) && !defined(_M_X64)\n\
         #error \"the AVX2 AOT backend requires x86-64\"\n\
         #endif\n\
         #if !defined(__AVX2__)\n\
         #error \"compile generated C with AVX2 enabled (for example, -mavx2)\"\n\
         #endif\n\n",
    );

    writeln!(output, "#define KBC_RODATA_LEN {}", module.rodata.len()).unwrap();
    writeln!(output, "#define KBC_GLOBALS_LEN {}", module.globals.len()).unwrap();
    writeln!(output, "#define KBC_TLS_LEN {}", module.tls_len()).unwrap();
    writeln!(output, "#define KBC_STACK_LEN {STACK_SIZE}\n").unwrap();
    emit_rodata(&mut output, &module.rodata);
    emit_globals(&mut output, &module.globals);
    emit_tls(&mut output, &module.tls_template);
    output.push_str(
        "\
_Alignas(32) static uint8_t kbc_stack[KBC_STACK_LEN];

static inline _Noreturn void kbc_fail(const char *message) {
    fprintf(stderr, \"KBC AOT: %s\\n\", message);
    exit(1);
}

static inline _Noreturn void kbc_trap(uint32_t code) {
    fprintf(stderr, \"KBC trap %\" PRIu32 \"\\n\", code);
    exit(1);
}

static inline bool kbc_contains(uintptr_t base, size_t size, uintptr_t address, size_t length) {
    if (address < base) {
        return false;
    }
    const uintptr_t offset = address - base;
    return offset <= size && length <= size - (size_t)offset;
}

static inline const uint8_t *kbc_read_ptr(uint64_t address, size_t length) {
    const uintptr_t ptr = (uintptr_t)address;
    if (kbc_contains((uintptr_t)kbc_globals, KBC_GLOBALS_LEN, ptr, length)
            || kbc_contains((uintptr_t)kbc_rodata, KBC_RODATA_LEN, ptr, length)
            || kbc_contains((uintptr_t)kbc_tls, KBC_TLS_LEN, ptr, length)
            || kbc_contains((uintptr_t)kbc_stack, KBC_STACK_LEN, ptr, length)) {
        return (const uint8_t *)ptr;
    }
    kbc_fail(\"memory read is outside module memory\");
}

static inline uint8_t *kbc_write_ptr(uint64_t address, size_t length) {
    const uintptr_t ptr = (uintptr_t)address;
    if (kbc_contains((uintptr_t)kbc_globals, KBC_GLOBALS_LEN, ptr, length)
            || kbc_contains((uintptr_t)kbc_tls, KBC_TLS_LEN, ptr, length)
            || kbc_contains((uintptr_t)kbc_stack, KBC_STACK_LEN, ptr, length)) {
        return (uint8_t *)ptr;
    }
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

static inline uint32_t kbc_mask_bits(const uint8_t *vector, unsigned width) {
    const uint32_t bytes = (uint32_t)_mm256_movemask_epi8(
        _mm256_loadu_si256((const __m256i *)(const void *)vector));
    uint32_t lanes = 0;
    for (unsigned lane = 0; lane < 32u / width; ++lane) {
        lanes |= ((bytes >> (lane * width)) & 1u) << lane;
    }
    return lanes;
}

static inline uint64_t kbc_vgather_address(
    uint64_t base, uint64_t index, unsigned width, unsigned scale, bool is_unsigned) {
    __int128 displacement;
    if (is_unsigned) {
        displacement = (__int128)index * ((__int128)1 << scale);
    } else {
        const int64_t signed_index = kbc_vsign(index, width * 8u);
        displacement = (__int128)signed_index * ((__int128)1 << scale);
    }
    const __int128 address = (__int128)base + displacement;
    if (address < 0 || address > UINT64_MAX) {
        kbc_fail(\"vector gather address overflows\");
    }
    return (uint64_t)address;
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
    for index in 0..module.functions.len() {
        writeln!(
            output,
            "static inline bool kbc_fn{index}(uint64_t r[16], uint8_t vr[16][32], kbc_exception **pending);"
        )
        .unwrap();
    }
    output.push('\n');

    for (function_index, function) in module.functions.iter().enumerate() {
        emit_function(&mut output, module, function_index, function)?;
    }

    writeln!(
        output,
        "int main(void) {{\n\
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
) -> Result<(), KbcError> {
    let start = function.code_word_offset;
    let end = start + function.instruction_count;
    let words = &module.code[start..end];

    writeln!(
        output,
        "static inline bool kbc_fn{function_index}(uint64_t r[16], uint8_t vr[16][32], kbc_exception **pending) {{\n\
             \x20   const uint64_t entry_sp = r[15];"
    )
    .unwrap();
    for (pc, word) in words.iter().enumerate() {
        if (*word >> 24) as u8 == 0x07 {
            writeln!(
                output,
                "    uint64_t kbc_saved_{pc}[16];\n\
                     \x20   uint8_t kbc_saved_vr_{pc}[16][32];\n\
                     \x20   uint64_t kbc_call_{pc}[16];\n\
                     \x20   uint8_t kbc_call_vr_{pc}[16][32];"
            )
            .unwrap();
        }
    }
    output.push_str("    (void)vr;\n    (void)entry_sp;\n    (void)pending;\n    goto kbc_L0;\n");

    for (pc, word) in words.iter().copied().enumerate() {
        writeln!(output, "kbc_L{pc}: ;").unwrap();
        emit_instruction(output, module, function, function_index, pc, word)?;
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
        let region = &module.eh_regions[index];
        for clause in
            &module.eh_clauses[region.clause_start..region.clause_start + region.clause_count]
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
                let tag = &module.tags[clause.tag_index as usize];
                let signature = &module.signatures[tag.signature_index];
                let gpr_count = signature
                    .argument_types
                    .iter()
                    .filter(|ty| matches!(**ty, 0..=7 | 0x10))
                    .count();
                let vector_count = signature
                    .argument_types
                    .iter()
                    .filter(|ty| matches!(**ty, 8 | 9 | 0x11))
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

fn emit_instruction(
    output: &mut String,
    module: &Module,
    function: &Function,
    function_index: usize,
    pc: usize,
    word: u32,
) -> Result<(), KbcError> {
    let opcode = (word >> 24) as u8;
    let rd = ((word >> 20) & 0xF) as usize;
    let ra = ((word >> 16) & 0xF) as usize;
    let rb = ((word >> 12) & 0xF) as usize;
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
            if target >= module.functions.len() {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid direct call",
                ));
            }
            let callee_saved_mask = module.functions[target].callee_saved_mask;
            writeln!(
                output,
                "    if ((r[15] & 31u) != 0) kbc_fail(\"stack pointer is not 32-byte aligned at call\");\n\
                     \x20   memcpy(kbc_saved_{pc}, r, sizeof(kbc_saved_{pc}));\n\
                     \x20   memcpy(kbc_saved_vr_{pc}, vr, sizeof(kbc_saved_vr_{pc}));\n\
                     \x20   memset(kbc_call_{pc}, 0, sizeof(kbc_call_{pc}));\n\
                     \x20   memcpy(kbc_call_{pc}, r, 8u * sizeof(uint64_t));\n\
                     \x20   memcpy(kbc_call_{pc} + 10, r + 10, 4u * sizeof(uint64_t));\n\
                     \x20   kbc_call_{pc}[15] = r[15];\n\
                     \x20   memcpy(kbc_call_vr_{pc}, vr, sizeof(kbc_call_vr_{pc}));\n\
                     \x20   if (!kbc_fn{target}(kbc_call_{pc}, kbc_call_vr_{pc}, pending)) {{"
            )
            .unwrap();
            emit_exception_dispatch(output, module, function_index, pc, "        ")?;
            output.push_str("    }\n");
            writeln!(
                output,
                "    memcpy(r, kbc_call_{pc}, sizeof(kbc_call_{pc}));\n\
                     \x20   memcpy(vr, kbc_call_vr_{pc}, sizeof(kbc_call_vr_{pc}));"
            )
            .unwrap();
            for register in 10..=13 {
                if callee_saved_mask & (1 << register) != 0 {
                    writeln!(output, "    r[{register}] = kbc_saved_{pc}[{register}];").unwrap();
                }
                if callee_saved_mask & (1 << (register + 16)) != 0 {
                    writeln!(
                        output,
                        "    memcpy(vr[{register}], kbc_saved_vr_{pc}[{register}], 32);"
                    )
                    .unwrap();
                }
            }
            writeln!(
                output,
                "    r[15] = kbc_saved_{pc}[15];\n\
                     \x20   goto kbc_L{next};"
            )
            .unwrap();
        }
        0x0A => {
            writeln!(
                output,
                "    if (r[15] != entry_sp) kbc_fail(\"function returned with an unbalanced stack pointer\");\n\
                     \x20   return true;"
            )
            .unwrap();
        }
        0x0B => {
            let condition = word as u8 & 0xF;
            let expression = compare_expression(condition, ra, rb).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid integer comparison")
            })?;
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
            let expression = match opcode {
                0x12 => format!("r[{ra}] + r[{rb}]"),
                0x13 => format!("r[{ra}] - r[{rb}]"),
                0x14 => format!("r[{ra}] * r[{rb}]"),
                0x15 => format!(
                    "(uint64_t)(((__int128)(int64_t)r[{ra}] * (__int128)(int64_t)r[{rb}]) >> 64)"
                ),
                0x16 => format!(
                    "(uint64_t)(((unsigned __int128)r[{ra}] * (unsigned __int128)r[{rb}]) >> 64)"
                ),
                _ => unreachable!(),
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        0x17..=0x1A => {
            if opcode == 0x18 || opcode == 0x1A {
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
            let expression = match opcode {
                0x17 => format!("(uint64_t)((int64_t)r[{ra}] / (int64_t)r[{rb}])"),
                0x18 => format!("r[{ra}] / r[{rb}]"),
                0x19 => format!("(uint64_t)((int64_t)r[{ra}] % (int64_t)r[{rb}])"),
                0x1A => format!("r[{ra}] % r[{rb}]"),
                _ => unreachable!(),
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        0x1B..=0x1D => {
            let operator = match opcode {
                0x1B => "&",
                0x1C => "|",
                _ => "^",
            };
            writeln!(output, "    r[{rd}] = r[{ra}] {operator} r[{rb}];").unwrap();
        }
        0x1E => writeln!(output, "    r[{rd}] = ~r[{ra}];").unwrap(),
        0x1F..=0x21 => {
            let count = format!("(r[{rb}] & 63u)");
            let expression = match opcode {
                0x1F => format!("r[{ra}] << {count}"),
                0x20 => format!("r[{ra}] >> {count}"),
                0x21 => format!("(uint64_t)((int64_t)r[{ra}] >> {count})"),
                _ => unreachable!(),
            };
            writeln!(output, "    r[{rd}] = {expression};").unwrap();
        }
        0x22 => {
            let shift = ((word >> 4) & 0xFFF) & 63;
            writeln!(output, "    r[{rd}] = r[{ra}] << {shift};").unwrap();
        }
        0x23 => {
            let shift = ((word >> 4) & 0xFFF) & 63;
            if word & 0xF == 0 {
                writeln!(output, "    r[{rd}] = r[{ra}] >> {shift};").unwrap();
            } else {
                writeln!(
                    output,
                    "    r[{rd}] = (uint64_t)((int64_t)r[{ra}] >> {shift});"
                )
                .unwrap();
            }
        }
        0x24 => {
            let immediate = sign_extend((word >> 4) & 0xFFF, 12) as u64;
            let operator = match word & 0xF {
                0 => "&",
                1 => "|",
                2 => "^",
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid immediate ALU op",
                    ));
                }
            };
            writeln!(
                output,
                "    r[{rd}] = r[{ra}] {operator} UINT64_C(0x{immediate:016X});"
            )
            .unwrap();
        }
        0x25 => {
            let operation = match word & 0xFF {
                0 => "kbc_clz64",
                1 => "kbc_ctz64",
                2 => "kbc_popcnt64",
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid bit-count op",
                    ));
                }
            };
            writeln!(output, "    r[{rd}] = {operation}(r[{ra}]);").unwrap();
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
            let displacement = sign_extend((word >> 4) & 0xFFF, 12);
            let address = format!("kbc_addr_{pc}");
            writeln!(
                output,
                "    uint64_t {address} = kbc_addr_add(r[{ra}], ({displacement}LL));"
            )
            .unwrap();
            if opcode == 0x2C || opcode == 0x2D {
                if opcode == 0x2D {
                    writeln!(
                        output,
                        "    if (((uintptr_t){address} & 31u) != 0) kbc_fail(\"aligned vector load address is not 32-byte aligned\");"
                    )
                    .unwrap();
                }
                writeln!(
                    output,
                    "    const uint8_t *kbc_ptr_{pc} = kbc_read_ptr({address}, 32);"
                )
                .unwrap();
                let load_intrinsic = if opcode == 0x2D {
                    "_mm256_load_si256"
                } else {
                    "_mm256_loadu_si256"
                };
                writeln!(
                    output,
                    "    _mm256_storeu_si256((__m256i *)(void *)vr[{rd}], {load_intrinsic}((const __m256i *)(const void *)kbc_ptr_{pc}));"
                )
                .unwrap();
            } else {
                if opcode == 0x2F {
                    writeln!(
                        output,
                        "    if (((uintptr_t){address} & 31u) != 0) kbc_fail(\"aligned vector store address is not 32-byte aligned\");"
                    )
                    .unwrap();
                }
                writeln!(
                    output,
                    "    uint8_t *kbc_ptr_{pc} = kbc_write_ptr({address}, 32);"
                )
                .unwrap();
                let store_intrinsic = if opcode == 0x2F {
                    "_mm256_store_si256"
                } else {
                    "_mm256_storeu_si256"
                };
                writeln!(
                    output,
                    "    {store_intrinsic}((__m256i *)(void *)kbc_ptr_{pc}, _mm256_loadu_si256((const __m256i *)(const void *)vr[{rd}]));"
                )
                .unwrap();
            }
        }
        0x30 => {
            let offset = (word & 0x000F_FFFF) as usize;
            let bytes = module.rodata.get(offset..offset + 32).ok_or_else(|| {
                unsupported(
                    function_index,
                    pc,
                    opcode,
                    "vector constant is out of bounds",
                )
            })?;
            let _ = bytes;
            writeln!(output, "    memcpy(vr[{rd}], kbc_rodata + {offset}u, 32u);").unwrap();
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
                "    uint64_t kbc_addr_{pc} = kbc_addr_add(r[{ra}], ({displacement}LL));\n\
                     \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
                     \x20       const unsigned kbc_offset_{pc} = kbc_lane_{pc} * {width}u;",
                32 / width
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
        }
        0x38..=0x3B => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let operator = match opcode {
                0x38 => "+",
                0x39 => "-",
                0x3A => "*",
                _ => "/",
            };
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
        0x3C => {
            let type4 = ((word >> 4) & 0xF) as u8;
            let rc = ((word >> 8) & 0xF) as usize;
            let (get, set, fma) = match type4 {
                8 => ("kbc_get_f32", "kbc_set_f32", "fmaf"),
                9 => ("kbc_get_f64", "kbc_set_f64", "fma"),
                _ => {
                    return Err(unsupported(function_index, pc, opcode, "invalid FMA type"));
                }
            };
            let mut a = format!("{get}(vr, {ra})");
            let b = format!("{get}(vr, {rb})");
            let mut c = format!("{get}(vr, {rc})");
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
            writeln!(output, "    {set}(vr, {rd}, {fma}({a}, {b}, {c}));").unwrap();
        }
        0x3D | 0x3E => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let negate = opcode == 0x3E && word & 1 != 0;
            match type4 {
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
            writeln!(
                output,
                "    r[{rd}] = kbc_f2i_sat({source}, {width}u, {is_signed});"
            )
            .unwrap();
        }
        0x47 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            match type4 {
                8 => writeln!(
                    output,
                    "    kbc_set_f32(vr, {rd}, (float)kbc_get_f64(vr, {ra}));"
                )
                .unwrap(),
                9 => writeln!(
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
        0x4C => emit_vector_copy(output, rd, ra),
        0x4D..=0x50 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            emit_vector_binary(output, pc, opcode, rd, ra, rb, type4)?;
        }
        0x51 => {
            let rc = ((word >> 8) & 0xF) as usize;
            let type4 = ((word >> 4) & 0xF) as u8;
            let flags = (word & 0xF) as u8;
            if !matches!(type4, 8 | 9) || flags & !3 != 0 {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "invalid vector FMA encoding",
                ));
            }
            emit_vector_fma(output, pc, rd, ra, rb, rc, type4, flags)?;
        }
        0x52 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let (load, store, sqrt) = match type4 {
                8 => (
                    format!("_mm256_loadu_ps((const float *)(const void *)vr[{ra}])"),
                    format!("_mm256_storeu_ps((float *)(void *)vr[{rd}], {{}});"),
                    "_mm256_sqrt_ps",
                ),
                9 => (
                    format!("_mm256_loadu_pd((const double *)(const void *)vr[{ra}])"),
                    format!("_mm256_storeu_pd((double *)(void *)vr[{rd}], {{}});"),
                    "_mm256_sqrt_pd",
                ),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid vector sqrt type",
                    ));
                }
            };
            let intrinsic = format!("{sqrt}({load})");
            writeln!(output, "    {}", store.replace("{}", &intrinsic)).unwrap();
        }
        0x53 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let negate = word & 1 != 0;
            emit_vector_sign(output, pc, rd, ra, type4, negate)?;
        }
        0x54 => {
            let expression = match word & 0x3 {
                0 => format!(
                    "_mm256_and_si256(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]), _mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}]))"
                ),
                1 => format!(
                    "_mm256_or_si256(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]), _mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}]))"
                ),
                2 => format!(
                    "_mm256_xor_si256(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]), _mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}]))"
                ),
                3 => format!(
                    "_mm256_xor_si256(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}]), _mm256_set1_epi32(-1))"
                ),
                _ => unreachable!(),
            };
            emit_vector_store(output, rd, expression);
        }
        0x55 | 0x56 => {
            emit_vector_minmax(output, pc, opcode, rd, ra, rb, ((word >> 8) & 0xF) as u8)?;
        }
        0x57 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let mode = (word & 0x3) as u8;
            let (load, store, round) = match type4 {
                8 => (
                    format!("_mm256_loadu_ps((const float *)(const void *)vr[{ra}])"),
                    format!("_mm256_storeu_ps((float *)(void *)vr[{rd}], {{}});"),
                    [
                        "_MM_FROUND_TO_NEG_INF",
                        "_MM_FROUND_TO_POS_INF",
                        "_MM_FROUND_TO_ZERO",
                        "_MM_FROUND_TO_NEAREST_INT",
                    ][mode as usize],
                ),
                9 => (
                    format!("_mm256_loadu_pd((const double *)(const void *)vr[{ra}])"),
                    format!("_mm256_storeu_pd((double *)(void *)vr[{rd}], {{}});"),
                    [
                        "_MM_FROUND_TO_NEG_INF",
                        "_MM_FROUND_TO_POS_INF",
                        "_MM_FROUND_TO_ZERO",
                        "_MM_FROUND_TO_NEAREST_INT",
                    ][mode as usize],
                ),
                _ => {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "invalid vector rounding type",
                    ));
                }
            };
            let intrinsic = if type4 == 8 {
                format!("_mm256_round_ps({load}, {round} | _MM_FROUND_NO_EXC)")
            } else {
                format!("_mm256_round_pd({load}, {round} | _MM_FROUND_NO_EXC)")
            };
            writeln!(output, "    {}", store.replace("{}", &intrinsic)).unwrap();
        }
        0x58 | 0x59 => {
            emit_vector_shift(
                output,
                pc,
                opcode,
                rd,
                ra,
                rb,
                ((word >> 8) & 0xF) as u8,
                (word & 0xFF) as u8,
            )?;
        }
        0x5A => {
            emit_vector_compare(
                output,
                pc,
                ra,
                rb,
                ((word >> 8) & 0xF) as u8,
                (word & 0xFF) as u8,
            )?;
        }
        0x5B => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = vector_width(type4)
                .ok_or_else(|| unsupported(function_index, pc, opcode, "invalid tail-mask type"))?;
            let lanes = 32 / width;
            let lanes_expression = format!("{lanes}u");
            let (setr, set1) = match width {
                1 => ("_mm256_setr_epi8", "_mm256_set1_epi8"),
                2 => ("_mm256_setr_epi16", "_mm256_set1_epi16"),
                4 => ("_mm256_setr_epi32", "_mm256_set1_epi32"),
                8 => ("_mm256_setr_epi64x", "_mm256_set1_epi64x"),
                _ => unreachable!(),
            };
            let lane_args = (0..lanes)
                .map(|lane| format!("{lane}"))
                .collect::<Vec<_>>()
                .join(", ");
            let index_set = format!("{setr}({lane_args})");
            let count = format!("((r[{ra}] < {lanes_expression}) ? r[{ra}] : {lanes_expression})");
            let count_set = format!("{set1}((long long){count})");
            let compare = match width {
                1 => "_mm256_cmpgt_epi8",
                2 => "_mm256_cmpgt_epi16",
                4 => "_mm256_cmpgt_epi32",
                8 => "_mm256_cmpgt_epi64",
                _ => unreachable!(),
            };
            emit_vector_store(output, 14, format!("{compare}({count_set}, {index_set})"));
        }
        0x5C => emit_vector_mask_operation(
            output,
            pc,
            rb,
            ((word >> 8) & 0xF) as u8,
            (word & 0xFF) as u8,
        )?,
        0x5D => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = vector_width(type4)
                .ok_or_else(|| unsupported(function_index, pc, opcode, "invalid mask-test type"))?;
            let mode = (word & 0x3) as u8;
            writeln!(
                output,
                "    uint32_t kbc_maskbits_{pc} = kbc_mask_bits(vr[14], {width}u);\n\
                     \x20   r[{rd}] = {};\n",
                match mode {
                    0 => format!("(uint64_t)(kbc_maskbits_{pc} != 0)"),
                    1 => format!(
                        "(uint64_t)(kbc_maskbits_{pc} == 0x{:08X}u)",
                        if width == 8 {
                            0xFu32
                        } else {
                            (1u32 << (32 / width)) - 1
                        }
                    ),
                    2 => format!("(uint64_t)kbc_maskbits_{pc}"),
                    _ => unreachable!(),
                }
            )
            .unwrap();
        }
        0x5E => {
            let mask = "_mm256_loadu_si256((const __m256i *)(const void *)vr[14])";
            let lhs = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}])");
            let rhs = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}])");
            emit_vector_store(
                output,
                rd,
                format!("_mm256_blendv_epi8({rhs}, {lhs}, {mask})"),
            );
        }
        0x5F => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid vector broadcast type")
            })?;
            let lane = (word & 0x1F) as usize;
            if word & 0x80 == 0 {
                emit_broadcast_gpr(output, rd, ra, type4, width);
            } else {
                let lanes = 32 / width;
                if lane >= lanes {
                    return Err(unsupported(
                        function_index,
                        pc,
                        opcode,
                        "broadcast lane is out of range",
                    ));
                }
                let value = format!("kbc_vread(vr[{ra}], {lane}u, {width}u)");
                emit_broadcast_value(output, rd, type4, width, value);
            }
        }
        0x60 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid vector extract type")
            })?;
            let lane = (word & 0x1F) as usize;
            if lane >= 32 / width {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "extract lane is out of range",
                ));
            }
            if word & 0x80 == 0 {
                writeln!(
                    output,
                    "    r[{rd}] = kbc_vread(vr[{ra}], {lane}u, {width}u);"
                )
                .unwrap();
            } else {
                let value = format!("kbc_vread(vr[{ra}], {lane}u, {width}u)");
                writeln!(output, "    kbc_vwrite(vr[{rd}], 0u, {width}u, {value});").unwrap();
            }
        }
        0x61 => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid vector insert type")
            })?;
            let lane = (word & 0x1F) as usize;
            if lane >= 32 / width {
                return Err(unsupported(
                    function_index,
                    pc,
                    opcode,
                    "insert lane is out of range",
                ));
            }
            let value = if word & 0x80 == 0 {
                format!("r[{rb}]")
            } else {
                format!("kbc_vread(vr[{rb}], 0u, {width}u)")
            };
            writeln!(
                output,
                "    uint64_t kbc_insert_{pc} = {value};\n\
                     \x20   memcpy(vr[{rd}], vr[{ra}], 32u);\n\
                     \x20   kbc_vwrite(vr[{rd}], {lane}u, {width}u, kbc_insert_{pc});"
            )
            .unwrap();
        }
        0x62 | 0x63 => {
            emit_vector_zip(
                output,
                pc,
                opcode,
                rd,
                ra,
                rb,
                ((word >> 8) & 0xF) as u8,
                (word & 0xFF) as u8,
            )?;
        }
        0x64 => emit_vector_reverse(output, pc, rd, ra, ((word >> 8) & 0xF) as u8)?,
        0x65 => emit_vector_permute(output, pc, rd, ra, rb, ((word >> 8) & 0xF) as u8)?,
        0x66 => {
            let controls = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}])");
            let too_large = format!(
                "_mm256_cmpeq_epi8(_mm256_min_epu8({controls}, _mm256_set1_epi8(16)), _mm256_set1_epi8(16))"
            );
            let safe_controls = format!(
                "_mm256_or_si256({controls}, _mm256_and_si256({too_large}, _mm256_set1_epi8((char)0x80)))"
            );
            let source = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}])");
            emit_vector_store(
                output,
                rd,
                format!("_mm256_shuffle_epi8({source}, {safe_controls})"),
            );
        }
        0x67 => {
            emit_vector_reduce(
                output,
                pc,
                rd,
                ra,
                ((word >> 8) & 0xF) as u8,
                (word & 0xFF) as u8,
            )?;
        }
        0x68 | 0x69 => {
            emit_vector_conversion(
                output,
                pc,
                opcode,
                rd,
                ra,
                ((word >> 8) & 0xF) as u8,
                (word & 0xFF) as u8,
            )?;
        }
        0x6A | 0x6B => {
            emit_vector_widen_narrow(
                output,
                pc,
                opcode,
                rd,
                ra,
                rb,
                ((word >> 8) & 0xF) as u8,
                (word & 0xFF) as u8,
            )?;
        }
        0x6C => {
            let type4 = ((word >> 8) & 0xF) as u8;
            let width = vector_width(type4).ok_or_else(|| {
                unsupported(function_index, pc, opcode, "invalid vector average type")
            })?;
            if matches!(type4, 1 | 3) {
                let avg = if width == 1 {
                    "_mm256_avg_epu8"
                } else {
                    "_mm256_avg_epu16"
                };
                let lhs = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}])");
                let rhs = format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{rb}])");
                emit_vector_store(output, rd, format!("{avg}({lhs}, {rhs})"));
            } else if type4 >= 4 {
                emit_vector_average_avx2(output, pc, rd, ra, rb, type4, width);
            } else {
                emit_vector_average_fallback(output, pc, rd, ra, rb, type4, width);
            }
        }
        0x6D => emit_vector_gather(
            output,
            pc,
            rd,
            ra,
            rb,
            ((word >> 8) & 0xF) as u8,
            (word & 0xFF) as u8,
        )?,
        0x6E => emit_vector_dot4(
            output,
            pc,
            rd,
            ra,
            rb,
            ((word >> 8) & 0xF) as usize,
            (word & 0xFF) as u8,
        )?,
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
            if target >= module.functions.len() {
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
        0x7A => writeln!(output, "    _mm_pause();").unwrap(),
        _ => {
            return Err(unsupported(
                function_index,
                pc,
                opcode,
                "instruction has no AVX2 C lowering",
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

fn vector_width(type4: u8) -> Option<usize> {
    Some(match type4 {
        0 | 1 => 1,
        2 | 3 => 2,
        4 | 5 | 8 => 4,
        6 | 7 | 9 => 8,
        _ => return None,
    })
}

fn emit_vector_load(reg: usize) -> String {
    format!("_mm256_loadu_si256((const __m256i *)(const void *)vr[{reg}])")
}

fn emit_vector_store(output: &mut String, reg: usize, expression: String) {
    writeln!(
        output,
        "    _mm256_storeu_si256((__m256i *)(void *)vr[{reg}], {expression});"
    )
    .unwrap();
}

fn emit_vector_copy(output: &mut String, rd: usize, ra: usize) {
    emit_vector_store(output, rd, emit_vector_load(ra));
}

fn emit_vector_binary(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector binary element type".into()))?;
    if opcode == 0x50 && type4 < 8 {
        return Err(KbcError("invalid vector divide element type".into()));
    }
    if type4 >= 8 {
        let suffix = if type4 == 8 { "ps" } else { "pd" };
        let cast = if type4 == 8 {
            "_mm256_castps_si256"
        } else {
            "_mm256_castpd_si256"
        };
        let operation = match opcode {
            0x4D => "add",
            0x4E => "sub",
            0x4F => "mul",
            0x50 => "div",
            _ => unreachable!(),
        };
        emit_vector_store(
            output,
            rd,
            format!(
                "{cast}(_mm256_{operation}_{suffix}(_mm256_loadu_{suffix}((const {} *)(const void *)vr[{ra}]), _mm256_loadu_{suffix}((const {} *)(const void *)vr[{rb}])))",
                if type4 == 8 { "float" } else { "double" },
                if type4 == 8 { "float" } else { "double" },
            ),
        );
    } else if opcode == 0x4F && width == 1 {
        emit_vector_mul_i8(output, pc, rd, ra, rb, width);
    } else if opcode == 0x4F && width == 8 {
        emit_vector_mul_i64(output, pc, rd, ra, rb, width);
    } else {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        let operation = match opcode {
            0x4D => "add",
            0x4E => "sub",
            0x4F => "mullo",
            _ => unreachable!(),
        };
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_{operation}_{suffix}({}, {})",
                emit_vector_load(ra),
                emit_vector_load(rb)
            ),
        );
    }
    Ok(())
}

fn emit_vector_binary_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
    opcode: u8,
) {
    let operation = match opcode {
        0x4D => format!("kbc_a_{pc} + kbc_b_{pc}"),
        0x4E => format!("kbc_a_{pc} - kbc_b_{pc}"),
        0x4F => format!("kbc_a_{pc} * kbc_b_{pc}"),
        _ => unreachable!(),
    };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
             \x20       const uint64_t kbc_b_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u);\n\
             \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, ({operation}) & kbc_vmask({width}u));\n\
             \x20   }}",
        32 / width
    )
    .unwrap();
}

fn emit_commented_scalar(output: &mut String, scalar: &str) {
    output.push_str("    /* Scalar fallback retained for reference:\n");
    for line in scalar.lines() {
        writeln!(output, "     * {line}").unwrap();
    }
    output.push_str("     */\n");
}

fn emit_vector_mul_i8(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
) {
    let mut scalar = String::new();
    emit_vector_binary_scalar(&mut scalar, pc, rd, ra, rb, width, 0x4F);
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_mul_a_{pc} = {};\n\
         \x20   const __m256i kbc_mul_b_{pc} = {};\n\
         \x20   const __m256i kbc_mul_a_lo16_{pc} = _mm256_cvtepu8_epi16(_mm256_castsi256_si128(kbc_mul_a_{pc}));\n\
         \x20   const __m256i kbc_mul_a_hi16_{pc} = _mm256_cvtepu8_epi16(_mm256_extracti128_si256(kbc_mul_a_{pc}, 1));\n\
         \x20   const __m256i kbc_mul_b_lo16_{pc} = _mm256_cvtepu8_epi16(_mm256_castsi256_si128(kbc_mul_b_{pc}));\n\
         \x20   const __m256i kbc_mul_b_hi16_{pc} = _mm256_cvtepu8_epi16(_mm256_extracti128_si256(kbc_mul_b_{pc}, 1));\n\
         \x20   const __m256i kbc_mul_lo_{pc} = _mm256_and_si256(_mm256_mullo_epi16(kbc_mul_a_lo16_{pc}, kbc_mul_b_lo16_{pc}), _mm256_set1_epi16(0x00ff));\n\
         \x20   const __m256i kbc_mul_hi_{pc} = _mm256_and_si256(_mm256_mullo_epi16(kbc_mul_a_hi16_{pc}, kbc_mul_b_hi16_{pc}), _mm256_set1_epi16(0x00ff));\n\
         \x20   const __m256i kbc_mul_packed_{pc} = _mm256_packus_epi16(kbc_mul_lo_{pc}, kbc_mul_hi_{pc});",
        emit_vector_load(ra),
        emit_vector_load(rb)
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_permute4x64_epi64(kbc_mul_packed_{pc}, _MM_SHUFFLE(3, 1, 2, 0))"),
    );
}

fn emit_vector_mul_i64(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
) {
    let mut scalar = String::new();
    emit_vector_binary_scalar(&mut scalar, pc, rd, ra, rb, width, 0x4F);
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_mul_a_{pc} = {};\n\
         \x20   const __m256i kbc_mul_b_{pc} = {};\n\
         \x20   const __m256i kbc_mul_a_hi_{pc} = _mm256_srli_epi64(kbc_mul_a_{pc}, 32);\n\
         \x20   const __m256i kbc_mul_b_hi_{pc} = _mm256_srli_epi64(kbc_mul_b_{pc}, 32);\n\
         \x20   const __m256i kbc_mul_low_{pc} = _mm256_mul_epu32(kbc_mul_a_{pc}, kbc_mul_b_{pc});\n\
         \x20   const __m256i kbc_mul_cross_{pc} = _mm256_add_epi64(\n\
         \x20       _mm256_mul_epu32(kbc_mul_a_{pc}, kbc_mul_b_hi_{pc}),\n\
         \x20       _mm256_mul_epu32(kbc_mul_a_hi_{pc}, kbc_mul_b_{pc}));",
        emit_vector_load(ra),
        emit_vector_load(rb)
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_add_epi64(kbc_mul_low_{pc}, _mm256_slli_epi64(kbc_mul_cross_{pc}, 32))"),
    );
}

fn emit_vector_fma(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    type4: u8,
    flags: u8,
) -> Result<(), KbcError> {
    let mut scalar = String::new();
    emit_vector_fma_scalar(&mut scalar, pc, rd, ra, rb, rc, type4, flags);
    output.push_str("    /* Scalar fallback retained for reference:\n");
    for line in scalar.lines() {
        writeln!(output, "     * {line}").unwrap();
    }
    output.push_str("     */\n");

    let (suffix, cast) = if type4 == 8 {
        ("ps", "_mm256_castps_si256")
    } else {
        ("pd", "_mm256_castpd_si256")
    };
    let operation = match flags {
        0 => "fmadd",
        1 => "fmsub",
        2 => "fnmadd",
        3 => "fnmsub",
        _ => return Err(KbcError("invalid vector FMA flags".into())),
    };
    let element_type = if type4 == 8 { "float" } else { "double" };
    emit_vector_store(
        output,
        rd,
        format!(
            "{cast}(_mm256_{operation}_{suffix}(_mm256_loadu_{suffix}((const {element_type} *)(const void *)vr[{ra}]), _mm256_loadu_{suffix}((const {element_type} *)(const void *)vr[{rb}]), _mm256_loadu_{suffix}((const {element_type} *)(const void *)vr[{rc}])))"
        ),
    );
    Ok(())
}

fn emit_vector_fma_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    type4: u8,
    flags: u8,
) {
    let width = if type4 == 8 { 4 } else { 8 };
    let (neg_a, neg_c) = match flags {
        0 => ("", ""),
        1 => ("", "-"),
        2 => ("-", ""),
        _ => ("-", "-"),
    };
    let float_type = if type4 == 8 { "float" } else { "double" };
    let bits_type = if type4 == 8 { "uint32_t" } else { "uint64_t" };
    let bits_f = if type4 == 8 {
        "kbc_bits_f32"
    } else {
        "kbc_bits_f64"
    };
    let fma = if type4 == 8 { "fmaf" } else { "fma" };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
         \x20       const uint64_t kbc_abits_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
         \x20       const uint64_t kbc_bbits_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u);\n\
         \x20       const uint64_t kbc_cbits_{pc} = kbc_vread(vr[{rc}], kbc_lane_{pc}, {width}u);\n\
         \x20       const {float_type} kbc_fa_{pc} = {bits_f}(({bits_type})kbc_abits_{pc});\n\
         \x20       const {float_type} kbc_fb_{pc} = {bits_f}(({bits_type})kbc_bbits_{pc});\n\
         \x20       const {float_type} kbc_fc_{pc} = {bits_f}(({bits_type})kbc_cbits_{pc});\n\
         \x20       const {float_type} kbc_fr_{pc} = {fma}({neg_a}kbc_fa_{pc}, kbc_fb_{pc}, {neg_c}kbc_fc_{pc});\n\
         \x20       {bits_type} kbc_fbits_{pc}; memcpy(&kbc_fbits_{pc}, &kbc_fr_{pc}, sizeof(kbc_fbits_{pc}));\n\
         \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_fbits_{pc});\n\
         \x20   }}",
        32 / width
    )
    .unwrap();
}

fn emit_vector_sign(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    negate: bool,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector sign-operation type".into()))?;
    if type4 >= 8 {
        let value = emit_vector_load(ra);
        let sign = if type4 == 8 {
            "_mm256_set1_epi32((int)0x80000000u)"
        } else {
            "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))"
        };
        let expression = if negate {
            format!("_mm256_xor_si256({value}, {sign})")
        } else {
            format!("_mm256_andnot_si256({sign}, {value})")
        };
        emit_vector_store(output, rd, expression);
    } else if negate {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_sub_{suffix}(_mm256_setzero_si256(), {})",
                emit_vector_load(ra)
            ),
        );
    } else if type4 % 2 == 1 {
        emit_vector_copy(output, rd, ra);
    } else if width < 8 {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            _ => unreachable!(),
        };
        emit_vector_store(
            output,
            rd,
            format!("_mm256_abs_{suffix}({})", emit_vector_load(ra)),
        );
    } else {
        let mut scalar = String::new();
        writeln!(
            &mut scalar,
            "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
                 \x20       const uint64_t kbc_value_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, 8u);\n\
                 \x20       const int64_t kbc_signed_{pc} = kbc_vsign(kbc_value_{pc}, 64u);\n\
                 \x20       const uint64_t kbc_abs_{pc} = kbc_signed_{pc} < 0 ? 0u - kbc_value_{pc} : kbc_value_{pc};\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, 8u, kbc_abs_{pc});\n\
                 \x20   }}",
            32 / width
        )
        .unwrap();
        emit_commented_scalar(output, &scalar);
        let value = emit_vector_load(ra);
        writeln!(
            output,
            "    const __m256i kbc_abs_sign_{pc} = _mm256_cmpgt_epi64(_mm256_setzero_si256(), {value});"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_sub_epi64(_mm256_xor_si256({value}, kbc_abs_sign_{pc}), kbc_abs_sign_{pc})"
            ),
        );
    }
    Ok(())
}

fn emit_vector_minmax(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
) -> Result<(), KbcError> {
    let width = vector_width(type4)
        .ok_or_else(|| KbcError("invalid vector min/max element type".into()))?;
    if type4 < 8 && width < 8 {
        let signed = type4 % 2 == 0;
        let suffix = match (width, signed) {
            (1, true) => "epi8",
            (1, false) => "epu8",
            (2, true) => "epi16",
            (2, false) => "epu16",
            (4, true) => "epi32",
            (4, false) => "epu32",
            _ => unreachable!(),
        };
        let operation = if opcode == 0x55 { "min" } else { "max" };
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_{operation}_{suffix}({}, {})",
                emit_vector_load(ra),
                emit_vector_load(rb)
            ),
        );
    } else if type4 < 8 && width == 8 {
        let signed = type4 % 2 == 0;
        let condition = if signed {
            format!(
                "kbc_vsign(kbc_a_{pc}, 64u) {} kbc_vsign(kbc_b_{pc}, 64u)",
                if opcode == 0x55 { "<=" } else { ">=" }
            )
        } else {
            format!(
                "kbc_a_{pc} {} kbc_b_{pc}",
                if opcode == 0x55 { "<=" } else { ">=" }
            )
        };
        writeln!(
            output,
            "    /* Scalar fallback retained for reference:\n\
             \x20    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < 4u; ++kbc_lane_{pc}) {{\n\
             \x20        const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, 8u);\n\
             \x20        const uint64_t kbc_b_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, 8u);\n\
             \x20        kbc_vwrite(vr[{rd}], kbc_lane_{pc}, 8u, ({condition}) ? kbc_a_{pc} : kbc_b_{pc});\n\
             \x20    }}\n\
             \x20    */"
        )
        .unwrap();
        let lhs = format!("kbc_minmax_a_{pc}");
        let rhs = format!("kbc_minmax_b_{pc}");
        writeln!(
            output,
            "    const __m256i {lhs} = {};\n\
             \x20   const __m256i {rhs} = {};",
            emit_vector_load(ra),
            emit_vector_load(rb)
        )
        .unwrap();
        let (compare_lhs, compare_rhs) = if signed {
            (lhs.clone(), rhs.clone())
        } else {
            let sign = "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))";
            (
                format!("_mm256_xor_si256({lhs}, {sign})"),
                format!("_mm256_xor_si256({rhs}, {sign})"),
            )
        };
        let (compare_left, compare_right) = if opcode == 0x55 {
            (compare_lhs, compare_rhs)
        } else {
            (compare_rhs, compare_lhs)
        };
        let comparison = format!("_mm256_cmpgt_epi64({compare_left}, {compare_right})");
        emit_vector_store(
            output,
            rd,
            format!("_mm256_blendv_epi8({lhs}, {rhs}, {comparison})"),
        );
    } else {
        let mut scalar = String::new();
        emit_vector_minmax_scalar(&mut scalar, pc, rd, ra, rb, opcode, type4, width);
        emit_commented_scalar(output, &scalar);
        emit_vector_fp_minmax(output, pc, rd, ra, rb, opcode, type4);
    }
    Ok(())
}

fn emit_vector_minmax_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    opcode: u8,
    type4: u8,
    width: usize,
) {
    let operation = if opcode == 0x55 { "min" } else { "max" };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
             \x20       const uint64_t kbc_b_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u);",
        32 / width
    )
    .unwrap();
    if type4 == 8 {
        writeln!(
            output,
            "        const float kbc_result_{pc} = kbc_{operation}_f32(kbc_bits_f32((uint32_t)kbc_a_{pc}), kbc_bits_f32((uint32_t)kbc_b_{pc}));\n\
                 \x20       uint32_t kbc_bits_{pc}; memcpy(&kbc_bits_{pc}, &kbc_result_{pc}, sizeof(kbc_bits_{pc}));\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_bits_{pc});"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "        const double kbc_result_{pc} = kbc_{operation}_f64(kbc_bits_f64(kbc_a_{pc}), kbc_bits_f64(kbc_b_{pc}));\n\
                 \x20       uint64_t kbc_bits_{pc}; memcpy(&kbc_bits_{pc}, &kbc_result_{pc}, sizeof(kbc_bits_{pc}));\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_bits_{pc});"
        )
        .unwrap();
    }
    output.push_str("    }\n");
}

fn emit_vector_fp_minmax(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    opcode: u8,
    type4: u8,
) {
    let (suffix, vector_type, scalar_type, cast, zero, predicate) = if type4 == 8 {
        (
            "ps",
            "__m256",
            "float",
            "_mm256_castps_si256",
            "_mm256_setzero_ps()",
            "_CMP_EQ_OQ",
        )
    } else {
        (
            "pd",
            "__m256d",
            "double",
            "_mm256_castpd_si256",
            "_mm256_setzero_pd()",
            "_CMP_EQ_OQ",
        )
    };
    let intrinsic = if opcode == 0x55 { "min" } else { "max" };
    let zero_operation = if opcode == 0x55 { "or" } else { "and" };
    writeln!(
        output,
        "    const {vector_type} kbc_fp_a_{pc} = _mm256_loadu_{suffix}((const {scalar_type} *)(const void *)vr[{ra}]);\n\
         \x20   const {vector_type} kbc_fp_b_{pc} = _mm256_loadu_{suffix}((const {scalar_type} *)(const void *)vr[{rb}]);\n\
         \x20   const {vector_type} kbc_fp_nan_a_{pc} = _mm256_cmp_{suffix}(kbc_fp_a_{pc}, kbc_fp_a_{pc}, _CMP_UNORD_Q);\n\
         \x20   const {vector_type} kbc_fp_nan_b_{pc} = _mm256_cmp_{suffix}(kbc_fp_b_{pc}, kbc_fp_b_{pc}, _CMP_UNORD_Q);\n\
         \x20   const {vector_type} kbc_fp_base_{pc} = _mm256_{intrinsic}_{suffix}(kbc_fp_a_{pc}, kbc_fp_b_{pc});\n\
         \x20   const {vector_type} kbc_fp_one_nan_{pc} = _mm256_blendv_{suffix}(kbc_fp_base_{pc}, kbc_fp_a_{pc}, kbc_fp_nan_b_{pc});\n\
         \x20   const {vector_type} kbc_fp_nan_fixed_{pc} = _mm256_blendv_{suffix}(kbc_fp_one_nan_{pc}, kbc_fp_b_{pc}, kbc_fp_nan_a_{pc});\n\
         \x20   const {vector_type} kbc_fp_zero_mask_{pc} = _mm256_and_{suffix}(\n\
         \x20       _mm256_cmp_{suffix}(kbc_fp_a_{pc}, kbc_fp_b_{pc}, {predicate}),\n\
         \x20       _mm256_cmp_{suffix}(kbc_fp_a_{pc}, {zero}, {predicate}));\n\
         \x20   const __m256i kbc_fp_zero_bits_{pc} = _mm256_{zero_operation}_si256(\n\
         \x20       {cast}(kbc_fp_a_{pc}), {cast}(kbc_fp_b_{pc}));\n\
         \x20   const {vector_type} kbc_fp_zero_result_{pc} = _mm256_castsi256_{suffix}(kbc_fp_zero_bits_{pc});\n\
         \x20   const {vector_type} kbc_fp_result_{pc} = _mm256_blendv_{suffix}(kbc_fp_nan_fixed_{pc}, kbc_fp_zero_result_{pc}, kbc_fp_zero_mask_{pc});",
    )
    .unwrap();
    emit_vector_store(output, rd, format!("{cast}(kbc_fp_result_{pc})"));
}

fn emit_vector_shift(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    operation: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector shift element type".into()))?;
    let arithmetic = operation == 2;
    let left = operation == 0;
    if opcode == 0x58 && width == 8 && arithmetic {
        let mut scalar = String::new();
        emit_vector_shift_scalar(&mut scalar, pc, opcode, rd, ra, rb, width, left, arithmetic);
        emit_commented_scalar(output, &scalar);
        writeln!(
            output,
            "    const __m256i kbc_shift_value_{pc} = {};\n\
             \x20   const __m128i kbc_shift_count_{pc} = _mm_cvtsi64_si128((long long)(r[{rb}] & 63u));\n\
             \x20   const __m256i kbc_shift_sign_{pc} = _mm256_cmpgt_epi64(_mm256_setzero_si256(), kbc_shift_value_{pc});\n\
             \x20   const __m256i kbc_shift_logical_{pc} = _mm256_srl_epi64(kbc_shift_value_{pc}, kbc_shift_count_{pc});\n\
             \x20   const __m256i kbc_shift_fill_{pc} = _mm256_andnot_si256(_mm256_srl_epi64(kbc_shift_sign_{pc}, kbc_shift_count_{pc}), kbc_shift_sign_{pc});",
            emit_vector_load(ra)
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_or_si256(kbc_shift_logical_{pc}, kbc_shift_fill_{pc})"),
        );
    } else if opcode == 0x58 && width > 1 {
        let suffix = match width {
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        let intrinsic = if left {
            format!("_mm256_sll_{suffix}")
        } else if arithmetic {
            format!("_mm256_sra_{suffix}")
        } else {
            format!("_mm256_srl_{suffix}")
        };
        let bits = (width * 8 - 1) as u64;
        let count = format!("_mm_cvtsi64_si128((long long)(r[{rb}] & {bits}u))");
        emit_vector_store(
            output,
            rd,
            format!("{intrinsic}({}, {count})", emit_vector_load(ra)),
        );
    } else if opcode == 0x59 && width == 4 {
        let suffix = if left {
            "sllv"
        } else if arithmetic {
            "srav"
        } else {
            "srlv"
        };
        let counts = format!(
            "_mm256_and_si256({}, _mm256_set1_epi32({}))",
            emit_vector_load(rb),
            width * 8 - 1
        );
        emit_vector_store(
            output,
            rd,
            format!("_mm256_{suffix}_epi32({}, {counts})", emit_vector_load(ra)),
        );
    } else if opcode == 0x59 && width == 8 && !arithmetic {
        let suffix = if left { "sllv" } else { "srlv" };
        let counts = format!(
            "_mm256_and_si256({}, _mm256_set1_epi64x({}))",
            emit_vector_load(rb),
            width * 8 - 1
        );
        emit_vector_store(
            output,
            rd,
            format!("_mm256_{suffix}_epi64({}, {counts})", emit_vector_load(ra)),
        );
    } else if opcode == 0x59 && width == 8 && arithmetic {
        let mut scalar = String::new();
        emit_vector_shift_scalar(&mut scalar, pc, opcode, rd, ra, rb, width, left, arithmetic);
        emit_commented_scalar(output, &scalar);
        writeln!(
            output,
            "    const __m256i kbc_shift_value_{pc} = {};\n\
             \x20   const __m256i kbc_shift_counts_{pc} = _mm256_and_si256({}, _mm256_set1_epi64x(63));\n\
             \x20   const __m256i kbc_shift_sign_{pc} = _mm256_cmpgt_epi64(_mm256_setzero_si256(), kbc_shift_value_{pc});\n\
             \x20   const __m256i kbc_shift_logical_{pc} = _mm256_srlv_epi64(kbc_shift_value_{pc}, kbc_shift_counts_{pc});\n\
             \x20   const __m256i kbc_shift_fill_{pc} = _mm256_andnot_si256(_mm256_srlv_epi64(kbc_shift_sign_{pc}, kbc_shift_counts_{pc}), kbc_shift_sign_{pc});",
            emit_vector_load(ra),
            emit_vector_load(rb)
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_or_si256(kbc_shift_logical_{pc}, kbc_shift_fill_{pc})"),
        );
    } else {
        emit_vector_shift_scalar(output, pc, opcode, rd, ra, rb, width, left, arithmetic);
    }
    Ok(())
}

fn emit_vector_shift_scalar(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
    left: bool,
    arithmetic: bool,
) {
    let count = if opcode == 0x58 {
        format!("(r[{rb}] & {}u)", width * 8 - 1)
    } else {
        format!(
            "(kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u) & {}u)",
            width * 8 - 1
        )
    };
    let operation = if left {
        format!("kbc_a_{pc} << kbc_count_{pc}")
    } else if arithmetic {
        format!(
            "(uint64_t)(kbc_vsign(kbc_a_{pc}, {}u) >> kbc_count_{pc})",
            width * 8
        )
    } else {
        format!("kbc_a_{pc} >> kbc_count_{pc}")
    };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
             \x20       const unsigned kbc_count_{pc} = (unsigned){count};\n\
             \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, ({operation}) & kbc_vmask({width}u));\n\
             \x20   }}",
        32 / width
    )
    .unwrap();
}

fn emit_vector_compare(
    output: &mut String,
    pc: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector compare type".into()))?;
    let condition = flags & 0xF;
    let combine = (flags >> 4) & 3;
    if type4 >= 8 {
        let predicate = match condition {
            0 => "_CMP_EQ_OQ",
            1 => "_CMP_NEQ_UQ",
            2 => "_CMP_LT_OQ",
            3 => "_CMP_GE_OQ",
            4 => "_CMP_LE_OQ",
            5 => "_CMP_GT_OQ",
            _ => return Err(KbcError("invalid floating vector comparison".into())),
        };
        let suffix = if type4 == 8 { "ps" } else { "pd" };
        let scalar = if type4 == 8 { "float" } else { "double" };
        let cast = if type4 == 8 {
            "_mm256_castps_si256"
        } else {
            "_mm256_castpd_si256"
        };
        let cmp = format!(
            "{cast}(_mm256_cmp_{suffix}(_mm256_loadu_{suffix}((const {scalar} *)(const void *)vr[{ra}]), _mm256_loadu_{suffix}((const {scalar} *)(const void *)vr[{rb}]), {predicate}))"
        );
        let comparison = format!("({cmp})");
        let result = combine_mask_expression(combine, &comparison);
        emit_vector_store(output, 14, result);
    } else {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        let mut lhs = emit_vector_load(ra);
        let mut rhs = emit_vector_load(rb);
        if condition >= 6 {
            let sign = match width {
                1 => "_mm256_set1_epi8((char)0x80)",
                2 => "_mm256_set1_epi16((short)0x8000)",
                4 => "_mm256_set1_epi32((int)0x80000000u)",
                8 => "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))",
                _ => unreachable!(),
            };
            lhs = format!("_mm256_xor_si256({lhs}, {sign})");
            rhs = format!("_mm256_xor_si256({rhs}, {sign})");
        }
        let compare = match condition {
            0 => format!("_mm256_cmpeq_{suffix}({lhs}, {rhs})"),
            1 => format!(
                "_mm256_xor_si256(_mm256_cmpeq_{suffix}({lhs}, {rhs}), _mm256_set1_epi32(-1))"
            ),
            2 => format!("_mm256_cmpgt_{suffix}({rhs}, {lhs})"),
            3 => format!(
                "_mm256_xor_si256(_mm256_cmpgt_{suffix}({rhs}, {lhs}), _mm256_set1_epi32(-1))"
            ),
            4 => format!(
                "_mm256_xor_si256(_mm256_cmpgt_{suffix}({lhs}, {rhs}), _mm256_set1_epi32(-1))"
            ),
            5 => format!("_mm256_cmpgt_{suffix}({lhs}, {rhs})"),
            6 => format!("_mm256_cmpgt_{suffix}({rhs}, {lhs})"),
            7 => format!(
                "_mm256_xor_si256(_mm256_cmpgt_{suffix}({rhs}, {lhs}), _mm256_set1_epi32(-1))"
            ),
            8 => format!(
                "_mm256_xor_si256(_mm256_cmpgt_{suffix}({lhs}, {rhs}), _mm256_set1_epi32(-1))"
            ),
            9 => format!("_mm256_cmpgt_{suffix}({lhs}, {rhs})"),
            _ => return Err(KbcError("invalid integer vector comparison".into())),
        };
        let result = combine_mask_expression(combine, &compare);
        emit_vector_store(output, 14, result);
    }
    let _ = pc;
    Ok(())
}

fn combine_mask_expression(combine: u8, comparison: &str) -> String {
    match combine {
        0 => comparison.to_owned(),
        1 => format!("_mm256_and_si256({}, {comparison})", emit_vector_load(14)),
        2 => format!("_mm256_or_si256({}, {comparison})", emit_vector_load(14)),
        3 => format!("_mm256_xor_si256({}, {comparison})", emit_vector_load(14)),
        _ => unreachable!(),
    }
}

fn emit_vector_mask_operation(
    output: &mut String,
    _pc: usize,
    rb: usize,
    type4: u8,
    operation: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector mask operation type".into()))?;
    if operation == 3 {
        emit_vector_store(
            output,
            14,
            format!(
                "_mm256_xor_si256({}, _mm256_set1_epi32(-1))",
                emit_vector_load(14)
            ),
        );
        return Ok(());
    }
    let lanes = 32 / width;
    let setr = match width {
        1 => "_mm256_setr_epi8",
        2 => "_mm256_setr_epi16",
        4 => "_mm256_setr_epi32",
        8 => "_mm256_setr_epi64x",
        _ => unreachable!(),
    };
    let lane_args = (0..lanes)
        .map(|lane| format!("((r[{rb}] >> {lane}u) & 1u) ? -1 : 0"))
        .collect::<Vec<_>>()
        .join(", ");
    let rhs = format!("{setr}({lane_args})");
    let lhs = emit_vector_load(14);
    let expression = match operation {
        0 => format!("_mm256_and_si256({lhs}, {rhs})"),
        1 => format!("_mm256_or_si256({lhs}, {rhs})"),
        2 => format!("_mm256_xor_si256({lhs}, {rhs})"),
        4 => rhs,
        _ => return Err(KbcError("invalid vector mask operation".into())),
    };
    emit_vector_store(output, 14, expression);
    Ok(())
}

fn emit_broadcast_gpr(output: &mut String, rd: usize, ra: usize, type4: u8, width: usize) {
    let (intrinsic, cast) = match width {
        1 => ("_mm256_set1_epi8", "(char)"),
        2 => ("_mm256_set1_epi16", "(short)"),
        4 => ("_mm256_set1_epi32", "(int)"),
        8 => ("_mm256_set1_epi64x", "(long long)"),
        _ => unreachable!(),
    };
    let _ = type4;
    emit_vector_store(output, rd, format!("{intrinsic}({cast}r[{ra}])"));
}

fn emit_broadcast_value(output: &mut String, rd: usize, _type4: u8, width: usize, value: String) {
    let (intrinsic, cast) = match width {
        1 => ("_mm256_set1_epi8", "(char)"),
        2 => ("_mm256_set1_epi16", "(short)"),
        4 => ("_mm256_set1_epi32", "(int)"),
        8 => ("_mm256_set1_epi64x", "(long long)"),
        _ => unreachable!(),
    };
    emit_vector_store(output, rd, format!("{intrinsic}({cast}{value})"));
}

fn emit_vector_zip(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    half: u8,
) -> Result<(), KbcError> {
    let width = vector_width(type4).ok_or_else(|| KbcError("invalid vector zip type".into()))?;
    if opcode == 0x62 {
        let suffix = match width {
            1 => "epi8",
            2 => "epi16",
            4 => "epi32",
            8 => "epi64",
            _ => unreachable!(),
        };
        let operation = if half == 0 { "unpacklo" } else { "unpackhi" };
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_{operation}_{suffix}({}, {})",
                emit_vector_load(ra),
                emit_vector_load(rb)
            ),
        );
    } else {
        let mut scalar = String::new();
        emit_vector_zip_scalar(&mut scalar, pc, rd, ra, rb, width, half);
        emit_commented_scalar(output, &scalar);
        let mask_a = vector_unzip_shuffle_mask(width, half, false);
        let mask_b = vector_unzip_shuffle_mask(width, half, true);
        writeln!(
            output,
            "    const __m256i kbc_unzip_a_{pc} = _mm256_shuffle_epi8({}, {mask_a});\n\
             \x20   const __m256i kbc_unzip_b_{pc} = _mm256_shuffle_epi8({}, {mask_b});",
            emit_vector_load(ra),
            emit_vector_load(rb),
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_or_si256(kbc_unzip_a_{pc}, kbc_unzip_b_{pc})"),
        );
    }
    Ok(())
}

fn emit_vector_zip_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    width: usize,
    half: u8,
) {
    let lanes_per_half = 16 / width;
    let output_half_base = lanes_per_half / 2;
    writeln!(
        output,
        "    uint8_t kbc_zip_a_{pc}[32], kbc_zip_b_{pc}[32], kbc_zip_out_{pc}[32] = {{0}};\n\
             \x20   memcpy(kbc_zip_a_{pc}, vr[{ra}], 32u);\n\
             \x20   memcpy(kbc_zip_b_{pc}, vr[{rb}], 32u);\n\
             \x20   for (unsigned kbc_half_{pc} = 0; kbc_half_{pc} < 2u; ++kbc_half_{pc}) {{\n\
             \x20       for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20           const unsigned kbc_source_lane_{pc} = kbc_half_{pc} * {lanes_per_half}u + kbc_lane_{pc} * 2u + {half}u;\n\
             \x20           const unsigned kbc_out_a_{pc} = kbc_half_{pc} * {lanes_per_half}u + kbc_lane_{pc};\n\
             \x20           const unsigned kbc_out_b_{pc} = kbc_out_a_{pc} + {output_half_base}u;\n\
             \x20           memcpy(kbc_zip_out_{pc} + kbc_out_a_{pc} * {width}u, kbc_zip_a_{pc} + kbc_source_lane_{pc} * {width}u, {width}u);\n\
             \x20           memcpy(kbc_zip_out_{pc} + kbc_out_b_{pc} * {width}u, kbc_zip_b_{pc} + kbc_source_lane_{pc} * {width}u, {width}u);\n\
             \x20       }}\n\
             \x20   }}\n\
             \x20   memcpy(vr[{rd}], kbc_zip_out_{pc}, 32u);",
        lanes_per_half / 2,
    )
    .unwrap();
}

fn vector_unzip_shuffle_mask(width: usize, half: u8, source_b: bool) -> String {
    let controls = (0..32)
        .map(|byte| {
            let byte_in_half = byte % 16;
            let source_byte = if source_b {
                if byte_in_half < 8 {
                    return "-128".to_owned();
                }
                let output_lane = (byte_in_half - 8) / width;
                (output_lane * 2 + usize::from(half)) * width + (byte_in_half - 8) % width
            } else {
                if byte_in_half >= 8 {
                    return "-128".to_owned();
                }
                let output_lane = byte_in_half / width;
                (output_lane * 2 + usize::from(half)) * width + byte_in_half % width
            };
            source_byte.to_string()
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("_mm256_setr_epi8({controls})")
}

fn emit_vector_reverse(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector reverse type".into()))?;
    match width {
        4 => {
            emit_vector_store(
                output,
                rd,
                format!(
                    "_mm256_permutevar8x32_epi32({}, _mm256_setr_epi32(7, 6, 5, 4, 3, 2, 1, 0))",
                    emit_vector_load(ra)
                ),
            );
        }
        8 => emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_permute4x64_epi64({}, _MM_SHUFFLE(0, 1, 2, 3))",
                emit_vector_load(ra)
            ),
        ),
        1 | 2 => {
            let mut scalar = String::new();
            emit_vector_reverse_scalar(&mut scalar, pc, rd, ra, width);
            emit_commented_scalar(output, &scalar);
            let mask = vector_reverse_shuffle_mask(width);
            writeln!(
                output,
                "    const __m256i kbc_reverse_shuffled_{pc} = _mm256_shuffle_epi8({}, {mask});",
                emit_vector_load(ra)
            )
            .unwrap();
            emit_vector_store(
                output,
                rd,
                format!(
                    "_mm256_permute2x128_si256(kbc_reverse_shuffled_{pc}, kbc_reverse_shuffled_{pc}, 0x01)"
                ),
            );
        }
        _ => {
            emit_vector_reverse_scalar(output, pc, rd, ra, width);
        }
    }
    Ok(())
}

fn emit_vector_reverse_scalar(output: &mut String, pc: usize, rd: usize, ra: usize, width: usize) {
    writeln!(
        output,
        "    uint8_t kbc_reverse_{pc}[32]; memcpy(kbc_reverse_{pc}, vr[{ra}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       memcpy(vr[{rd}] + kbc_lane_{pc} * {width}u, kbc_reverse_{pc} + ({}u - 1u - kbc_lane_{pc}) * {width}u, {width}u);\n\
             \x20   }}",
        32 / width,
        32 / width,
    )
    .unwrap();
}

fn vector_reverse_shuffle_mask(width: usize) -> String {
    let controls = (0..32)
        .map(|byte| {
            let byte_in_half = byte % 16;
            let lane = byte_in_half / width;
            let lane_byte = byte_in_half % width;
            ((16 / width - 1 - lane) * width + lane_byte).to_string()
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("_mm256_setr_epi8({controls})")
}

fn emit_vector_permute(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector permute type".into()))?;
    if width == 4 {
        let indices = emit_vector_load(rb);
        let valid = format!(
            "_mm256_cmpeq_epi32(_mm256_and_si256({indices}, _mm256_set1_epi32((int)~7u)), _mm256_setzero_si256())"
        );
        let permuted = format!(
            "_mm256_permutevar8x32_epi32({}, {indices})",
            emit_vector_load(ra)
        );
        emit_vector_store(output, rd, format!("_mm256_and_si256({permuted}, {valid})"));
    } else {
        writeln!(
            output,
            "    const uint64_t kbc_index0_{pc} = kbc_vread(vr[{rb}], 0u, 8u);\n\
                 \x20   const uint64_t kbc_index1_{pc} = kbc_vread(vr[{rb}], 1u, 8u);\n\
                 \x20   const uint64_t kbc_index2_{pc} = kbc_vread(vr[{rb}], 2u, 8u);\n\
                 \x20   const uint64_t kbc_index3_{pc} = kbc_vread(vr[{rb}], 3u, 8u);\n\
                 \x20   const __m256i kbc_perm_control_{pc} = _mm256_setr_epi32(\n\
                 \x20       (int)((kbc_index0_{pc} & 3u) * 2u), (int)((kbc_index0_{pc} & 3u) * 2u + 1u),\n\
                 \x20       (int)((kbc_index1_{pc} & 3u) * 2u), (int)((kbc_index1_{pc} & 3u) * 2u + 1u),\n\
                 \x20       (int)((kbc_index2_{pc} & 3u) * 2u), (int)((kbc_index2_{pc} & 3u) * 2u + 1u),\n\
                 \x20       (int)((kbc_index3_{pc} & 3u) * 2u), (int)((kbc_index3_{pc} & 3u) * 2u + 1u));\n\
                 \x20   const __m256i kbc_perm_valid_{pc} = _mm256_setr_epi64x(\n\
                 \x20       kbc_index0_{pc} < 4u ? -1LL : 0LL, kbc_index1_{pc} < 4u ? -1LL : 0LL,\n\
                 \x20       kbc_index2_{pc} < 4u ? -1LL : 0LL, kbc_index3_{pc} < 4u ? -1LL : 0LL);\n\
                 \x20   const __m256i kbc_permuted_{pc} = _mm256_permutevar8x32_epi32({}, kbc_perm_control_{pc});\n\
                 \x20   _mm256_storeu_si256((__m256i *)(void *)vr[{rd}], _mm256_and_si256(kbc_permuted_{pc}, kbc_perm_valid_{pc}));",
            emit_vector_load(ra)
        )
        .unwrap();
    }
    Ok(())
}

fn emit_vector_reduce(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    operation: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector reduction type".into()))?;
    if operation > 5 || (operation >= 3 && type4 >= 8) {
        return Err(KbcError("invalid vector reduction operation".into()));
    }
    if type4 < 8 {
        let mut scalar = String::new();
        emit_vector_reduce_scalar(&mut scalar, pc, rd, ra, type4, operation)?;
        emit_commented_scalar(output, &scalar);
        emit_vector_reduce_avx2(output, pc, rd, ra, type4, operation, width);
    } else {
        emit_vector_reduce_scalar(output, pc, rd, ra, type4, operation)?;
    }
    Ok(())
}

fn emit_vector_reduce_avx2(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    operation: u8,
    width: usize,
) {
    let mut stage = 0usize;
    let mut current = format!("kbc_reduce_vec_{pc}_{stage}");
    writeln!(
        output,
        "    const __m256i {current} = {};",
        emit_vector_load(ra)
    )
    .unwrap();
    stage += 1;

    let cross = format!("kbc_reduce_vec_{pc}_{stage}");
    writeln!(
        output,
        "    const __m256i {cross} = _mm256_permute2x128_si256({current}, {current}, 0x01);"
    )
    .unwrap();
    stage += 1;
    let next = format!("kbc_reduce_vec_{pc}_{stage}");
    writeln!(
        output,
        "    const __m256i {next} = {};",
        vector_reduce_combine(&current, &cross, type4, operation, width)
    )
    .unwrap();
    current = next;
    stage += 1;

    let mut shuffle_step = (16 / width) / 2;
    while shuffle_step != 0 {
        let shuffled = format!("kbc_reduce_vec_{pc}_{stage}");
        writeln!(
            output,
            "    const __m256i {shuffled} = _mm256_shuffle_epi8({current}, {});",
            vector_reduce_shuffle_mask(width, shuffle_step)
        )
        .unwrap();
        stage += 1;
        let next = format!("kbc_reduce_vec_{pc}_{stage}");
        writeln!(
            output,
            "    const __m256i {next} = {};",
            vector_reduce_combine(&current, &shuffled, type4, operation, width)
        )
        .unwrap();
        current = next;
        stage += 1;
        shuffle_step /= 2;
    }

    writeln!(
        output,
        "    uint64_t kbc_reduce_result_{pc} = 0;\n\
         \x20   memcpy(&kbc_reduce_result_{pc}, &{current}, {width}u);\n\
         \x20   kbc_vwrite(vr[{rd}], 0u, {width}u, kbc_reduce_result_{pc});"
    )
    .unwrap();
}

fn vector_reduce_combine(lhs: &str, rhs: &str, type4: u8, operation: u8, width: usize) -> String {
    match operation {
        0 => {
            let suffix = match width {
                1 => "epi8",
                2 => "epi16",
                4 => "epi32",
                8 => "epi64",
                _ => unreachable!(),
            };
            format!("_mm256_add_{suffix}({lhs}, {rhs})")
        }
        1 | 2 if width < 8 => {
            let signed = type4 % 2 == 0;
            let suffix = match (width, signed) {
                (1, true) => "epi8",
                (1, false) => "epu8",
                (2, true) => "epi16",
                (2, false) => "epu16",
                (4, true) => "epi32",
                (4, false) => "epu32",
                _ => unreachable!(),
            };
            format!(
                "_mm256_{}_{}({lhs}, {rhs})",
                if operation == 1 { "min" } else { "max" },
                suffix
            )
        }
        1 | 2 => {
            let signed = type4 % 2 == 0;
            let (compare_lhs, compare_rhs) = if signed {
                (lhs.to_owned(), rhs.to_owned())
            } else {
                let sign = "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))";
                (
                    format!("_mm256_xor_si256({lhs}, {sign})"),
                    format!("_mm256_xor_si256({rhs}, {sign})"),
                )
            };
            let (compare_left, compare_right) = if operation == 1 {
                (compare_lhs, compare_rhs)
            } else {
                (compare_rhs, compare_lhs)
            };
            let comparison = format!("_mm256_cmpgt_epi64({compare_left}, {compare_right})");
            format!("_mm256_blendv_epi8({lhs}, {rhs}, {comparison})")
        }
        3 => format!("_mm256_and_si256({lhs}, {rhs})"),
        4 => format!("_mm256_or_si256({lhs}, {rhs})"),
        5 => format!("_mm256_xor_si256({lhs}, {rhs})"),
        _ => unreachable!(),
    }
}

fn vector_reduce_shuffle_mask(width: usize, step: usize) -> String {
    let controls = (0..32)
        .map(|byte| {
            let half_byte = byte % 16;
            let lane = half_byte / width;
            let lane_byte = half_byte % width;
            (lane ^ step) * width + lane_byte
        })
        .map(|control| control.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    format!("_mm256_setr_epi8({controls})")
}

fn emit_vector_reduce_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    operation: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector reduction type".into()))?;
    if operation > 5 || (operation >= 3 && type4 >= 8) {
        return Err(KbcError("invalid vector reduction operation".into()));
    }
    writeln!(
        output,
        "    uint64_t kbc_reduce_{pc} = kbc_vread(vr[{ra}], 0u, {width}u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 1u; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_value_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);",
        32 / width
    )
    .unwrap();
    let expression = match operation {
        0 if type4 == 8 => format!(
            "kbc_bits_f32((uint32_t)kbc_reduce_{pc}) + kbc_bits_f32((uint32_t)kbc_value_{pc})"
        ),
        0 if type4 == 9 => format!("kbc_bits_f64(kbc_reduce_{pc}) + kbc_bits_f64(kbc_value_{pc})"),
        0 => format!("(kbc_reduce_{pc} + kbc_value_{pc}) & kbc_vmask({width}u)"),
        1 | 2 if type4 == 8 => format!(
            "kbc_{}_f32(kbc_bits_f32((uint32_t)kbc_reduce_{pc}), kbc_bits_f32((uint32_t)kbc_value_{pc}))",
            if operation == 1 { "min" } else { "max" }
        ),
        1 | 2 if type4 == 9 => format!(
            "kbc_{}_f64(kbc_bits_f64(kbc_reduce_{pc}), kbc_bits_f64(kbc_value_{pc}))",
            if operation == 1 { "min" } else { "max" }
        ),
        1 | 2 if type4 % 2 == 0 => format!(
            "(kbc_vsign(kbc_reduce_{pc}, {}u) {} kbc_vsign(kbc_value_{pc}, {}u)) ? kbc_reduce_{pc} : kbc_value_{pc}",
            width * 8,
            if operation == 1 { "<=" } else { ">=" },
            width * 8
        ),
        1 | 2 => format!(
            "(kbc_reduce_{pc} {} kbc_value_{pc}) ? kbc_reduce_{pc} : kbc_value_{pc}",
            if operation == 1 { "<=" } else { ">=" }
        ),
        3 => format!("kbc_reduce_{pc} & kbc_value_{pc}"),
        4 => format!("kbc_reduce_{pc} | kbc_value_{pc}"),
        5 => format!("kbc_reduce_{pc} ^ kbc_value_{pc}"),
        _ => unreachable!(),
    };
    if operation == 0 && type4 >= 8 {
        writeln!(
            output,
            "        const {} kbc_fp_reduce_{pc} = {expression};\n\
                 \x20       memcpy(&kbc_reduce_{pc}, &kbc_fp_reduce_{pc}, {width}u);",
            if type4 == 8 { "float" } else { "double" }
        )
        .unwrap();
    } else if matches!(operation, 1 | 2) && type4 >= 8 {
        writeln!(
            output,
            "        const {} kbc_fp_reduce_{pc} = {expression};\n\
                 \x20       memcpy(&kbc_reduce_{pc}, &kbc_fp_reduce_{pc}, {width}u);",
            if type4 == 8 { "float" } else { "double" }
        )
        .unwrap();
    } else {
        writeln!(output, "        kbc_reduce_{pc} = {expression};").unwrap();
    }
    output.push_str("    }\n");
    writeln!(
        output,
        "    kbc_vwrite(vr[{rd}], 0u, {width}u, kbc_reduce_{pc});"
    )
    .unwrap();
    Ok(())
}

fn emit_vector_conversion(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    type4: u8,
    flags: u8,
) -> Result<(), KbcError> {
    let width =
        vector_width(type4).ok_or_else(|| KbcError("invalid vector conversion type".into()))?;
    if !matches!(type4, 8 | 9) || flags > 1 {
        return Err(KbcError(
            "invalid vector conversion type or signedness".into(),
        ));
    }
    let signed = flags == 0;
    if opcode == 0x68 && type4 == 8 && signed {
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_castps_si256(_mm256_cvtepi32_ps(_mm256_loadu_si256((const __m256i *)(const void *)vr[{ra}])))"
            ),
        );
        return Ok(());
    }
    if opcode == 0x68 && type4 == 8 && !signed {
        let mut scalar = String::new();
        emit_vector_conversion_scalar(&mut scalar, pc, opcode, rd, ra, type4, flags, width);
        emit_commented_scalar(output, &scalar);
        writeln!(
            output,
            "    const __m256i kbc_i2f_u32_{pc} = {};\n\
             \x20   const __m256i kbc_i2f_u32_low_{pc} = _mm256_and_si256(kbc_i2f_u32_{pc}, _mm256_set1_epi32(0xffff));\n\
             \x20   const __m256i kbc_i2f_u32_high_{pc} = _mm256_srli_epi32(kbc_i2f_u32_{pc}, 16);\n\
             \x20   const __m256 kbc_i2f_u32_low_float_{pc} = _mm256_cvtepi32_ps(kbc_i2f_u32_low_{pc});\n\
             \x20   const __m256 kbc_i2f_u32_high_float_{pc} = _mm256_cvtepi32_ps(kbc_i2f_u32_high_{pc});\n\
             \x20   const __m256 kbc_i2f_u32_scaled_{pc} = _mm256_mul_ps(kbc_i2f_u32_high_float_{pc}, _mm256_set1_ps(65536.0f));",
            emit_vector_load(ra)
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_castps_si256(_mm256_add_ps(kbc_i2f_u32_scaled_{pc}, kbc_i2f_u32_low_float_{pc}))"
            ),
        );
        return Ok(());
    }
    if opcode == 0x68 && type4 == 9 {
        let mut scalar = String::new();
        emit_vector_conversion_scalar(&mut scalar, pc, opcode, rd, ra, type4, flags, width);
        emit_commented_scalar(output, &scalar);
        emit_vector_i64_to_f64(output, pc, rd, ra, signed);
        return Ok(());
    }
    if opcode == 0x69 && type4 == 8 {
        let mut scalar = String::new();
        emit_vector_conversion_scalar(&mut scalar, pc, opcode, rd, ra, type4, flags, width);
        emit_commented_scalar(output, &scalar);
        emit_vector_f32_to_i32(output, pc, rd, ra, signed);
        return Ok(());
    }
    if opcode == 0x69 && type4 == 9 {
        let mut scalar = String::new();
        emit_vector_conversion_scalar(&mut scalar, pc, opcode, rd, ra, type4, flags, width);
        emit_commented_scalar(output, &scalar);
        emit_vector_f64_to_i64(output, pc, rd, ra, signed);
        return Ok(());
    }
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_value_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);",
        32 / width
    )
    .unwrap();
    if opcode == 0x68 {
        let expression = match (type4, signed) {
            (8, true) => format!("(float)(int32_t)(uint32_t)kbc_value_{pc}"),
            (8, false) => format!("(float)(uint32_t)kbc_value_{pc}"),
            (9, true) => format!("(double)(int64_t)kbc_value_{pc}"),
            (9, false) => format!("(double)kbc_value_{pc}"),
            _ => unreachable!(),
        };
        let float_type = if type4 == 8 { "float" } else { "double" };
        writeln!(
            output,
            "        const {float_type} kbc_converted_{pc} = {expression};\n\
                 \x20       uint64_t kbc_bits_{pc} = 0; memcpy(&kbc_bits_{pc}, &kbc_converted_{pc}, {width}u);\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_bits_{pc});"
        )
        .unwrap();
    } else {
        let float_expr = if type4 == 8 {
            format!("kbc_bits_f32((uint32_t)kbc_value_{pc})")
        } else {
            format!("kbc_bits_f64(kbc_value_{pc})")
        };
        writeln!(
            output,
            "        const uint64_t kbc_converted_{pc} = kbc_f2i_sat((double)({float_expr}), {}u, {signed});\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_converted_{pc});",
            if type4 == 8 { 32 } else { 64 }
        )
        .unwrap();
    }
    output.push_str("    }\n");
    Ok(())
}

fn emit_vector_conversion_scalar(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    type4: u8,
    flags: u8,
    width: usize,
) {
    let signed = flags == 0;
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_value_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);",
        32 / width
    )
    .unwrap();
    if opcode == 0x68 {
        let expression = match (type4, signed) {
            (8, true) => format!("(float)(int32_t)(uint32_t)kbc_value_{pc}"),
            (8, false) => format!("(float)(uint32_t)kbc_value_{pc}"),
            (9, true) => format!("(double)(int64_t)kbc_value_{pc}"),
            (9, false) => format!("(double)kbc_value_{pc}"),
            _ => unreachable!(),
        };
        let float_type = if type4 == 8 { "float" } else { "double" };
        writeln!(
            output,
            "        const {float_type} kbc_converted_{pc} = {expression};\n\
                 \x20       uint64_t kbc_bits_{pc} = 0; memcpy(&kbc_bits_{pc}, &kbc_converted_{pc}, {width}u);\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_bits_{pc});"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "        const uint64_t kbc_converted_{pc} = kbc_f2i_sat((double)kbc_bits_f32((uint32_t)kbc_value_{pc}), 32u, {signed});\n\
                 \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, kbc_converted_{pc});"
        )
        .unwrap();
    }
    output.push_str("    }\n");
}

fn emit_vector_f32_to_i32(output: &mut String, pc: usize, rd: usize, ra: usize, signed: bool) {
    writeln!(
        output,
        "    const __m256 kbc_f2i_f32_{pc} = _mm256_loadu_ps((const float *)(const void *)vr[{ra}]);\n\
         \x20   const __m256 kbc_f2i_nan_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, kbc_f2i_f32_{pc}, _CMP_UNORD_Q);"
    )
    .unwrap();
    if signed {
        writeln!(
            output,
            "    const __m256i kbc_f2i_truncated_{pc} = _mm256_cvttps_epi32(kbc_f2i_f32_{pc});\n\
             \x20   const __m256 kbc_f2i_high_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, _mm256_set1_ps(2147483648.0f), _CMP_GE_OQ);\n\
             \x20   const __m256 kbc_f2i_low_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, _mm256_set1_ps(-2147483648.0f), _CMP_LE_OQ);\n\
             \x20   const __m256i kbc_f2i_high_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_truncated_{pc}, _mm256_set1_epi32(INT32_MAX), _mm256_castps_si256(kbc_f2i_high_{pc}));\n\
             \x20   const __m256i kbc_f2i_low_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_high_clamped_{pc}, _mm256_set1_epi32(INT32_MIN), _mm256_castps_si256(kbc_f2i_low_{pc}));"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_blendv_epi8(kbc_f2i_low_clamped_{pc}, _mm256_setzero_si256(), _mm256_castps_si256(kbc_f2i_nan_{pc}))"
            ),
        );
    } else {
        writeln!(
            output,
            "    const __m256 kbc_f2i_half_range_{pc} = _mm256_set1_ps(2147483648.0f);\n\
             \x20   const __m256 kbc_f2i_high_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, kbc_f2i_half_range_{pc}, _CMP_GE_OQ);\n\
             \x20   const __m256i kbc_f2i_low_conversion_{pc} = _mm256_cvttps_epi32(kbc_f2i_f32_{pc});\n\
             \x20   const __m256i kbc_f2i_high_conversion_{pc} = _mm256_xor_si256(\n\
             \x20       _mm256_cvttps_epi32(_mm256_sub_ps(kbc_f2i_f32_{pc}, kbc_f2i_half_range_{pc})),\n\
             \x20       _mm256_set1_epi32((int)0x80000000u));\n\
             \x20   const __m256i kbc_f2i_range_value_{pc} = _mm256_blendv_epi8(\n\
             \x20       kbc_f2i_low_conversion_{pc}, kbc_f2i_high_conversion_{pc}, _mm256_castps_si256(kbc_f2i_high_{pc}));\n\
             \x20   const __m256 kbc_f2i_nonpositive_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, _mm256_setzero_ps(), _CMP_LE_OQ);\n\
             \x20   const __m256 kbc_f2i_overflow_{pc} = _mm256_cmp_ps(kbc_f2i_f32_{pc}, _mm256_set1_ps(4294967296.0f), _CMP_GE_OQ);\n\
             \x20   const __m256i kbc_f2i_nonnegative_value_{pc} = _mm256_blendv_epi8(kbc_f2i_range_value_{pc}, _mm256_setzero_si256(), _mm256_castps_si256(kbc_f2i_nonpositive_{pc}));\n\
             \x20   const __m256i kbc_f2i_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_nonnegative_value_{pc}, _mm256_set1_epi32(-1), _mm256_castps_si256(kbc_f2i_overflow_{pc}));"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_blendv_epi8(kbc_f2i_clamped_{pc}, _mm256_setzero_si256(), _mm256_castps_si256(kbc_f2i_nan_{pc}))"
            ),
        );
    }
}

fn emit_vector_i64_to_f64(output: &mut String, pc: usize, rd: usize, ra: usize, signed: bool) {
    writeln!(
        output,
        "    const __m256i kbc_i2f_i64_{pc} = {};\n\
         \x20   const __m256i kbc_i2f_low_vec_{pc} = _mm256_permutevar8x32_epi32(kbc_i2f_i64_{pc}, _mm256_setr_epi32(0, 2, 4, 6, 0, 2, 4, 6));\n\
         \x20   const __m256i kbc_i2f_high_vec_{pc} = _mm256_permutevar8x32_epi32(kbc_i2f_i64_{pc}, _mm256_setr_epi32(1, 3, 5, 7, 1, 3, 5, 7));\n\
         \x20   const __m128i kbc_i2f_low32_{pc} = _mm256_castsi256_si128(kbc_i2f_low_vec_{pc});\n\
         \x20   const __m128i kbc_i2f_high32_{pc} = _mm256_castsi256_si128(kbc_i2f_high_vec_{pc});",
        emit_vector_load(ra)
    )
    .unwrap();
    if signed {
        writeln!(
            output,
            "    const __m256d kbc_i2f_high_double_{pc} = _mm256_cvtepi32_pd(kbc_i2f_high32_{pc});"
        )
        .unwrap();
    } else {
        emit_u32_to_f64(output, pc, "high", "kbc_i2f_high32");
    }
    emit_u32_to_f64(output, pc, "low", "kbc_i2f_low32");
    writeln!(
        output,
        "    const __m256d kbc_i2f_high_scaled_{pc} = _mm256_mul_pd(kbc_i2f_high_double_{pc}, _mm256_set1_pd(4294967296.0));\n\
         \x20   const __m256d kbc_i2f_result_{pc} = _mm256_add_pd(kbc_i2f_high_scaled_{pc}, kbc_i2f_low_double_{pc});"
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_castpd_si256(kbc_i2f_result_{pc})"),
    );
}

fn emit_u32_to_f64(output: &mut String, pc: usize, name: &str, source: &str) {
    writeln!(
        output,
        "    const __m128i kbc_i2f_{name}_sign32_{pc} = _mm_cmplt_epi32({source}_{pc}, _mm_setzero_si128());\n\
         \x20   const __m256d kbc_i2f_{name}_signed_double_{pc} = _mm256_cvtepi32_pd({source}_{pc});\n\
         \x20   const __m256i kbc_i2f_{name}_sign64_{pc} = _mm256_cvtepi32_epi64(kbc_i2f_{name}_sign32_{pc});\n\
         \x20   const __m256d kbc_i2f_{name}_correction_{pc} = _mm256_and_pd(_mm256_castsi256_pd(kbc_i2f_{name}_sign64_{pc}), _mm256_set1_pd(4294967296.0));\n\
         \x20   const __m256d kbc_i2f_{name}_double_{pc} = _mm256_add_pd(kbc_i2f_{name}_signed_double_{pc}, kbc_i2f_{name}_correction_{pc});"
    )
    .unwrap();
}

fn emit_f64_to_u32_bits(output: &mut String, pc: usize, name: &str, input: &str) {
    writeln!(
        output,
        "    const __m256d kbc_f2i_{name}_high_mask_{pc} = _mm256_cmp_pd({input}, _mm256_set1_pd(2147483648.0), _CMP_GE_OQ);\n\
         \x20   const __m128i kbc_f2i_{name}_low_{pc} = _mm256_cvttpd_epi32({input});\n\
         \x20   const __m128i kbc_f2i_{name}_upper_{pc} = _mm256_cvttpd_epi32(_mm256_sub_pd({input}, _mm256_set1_pd(2147483648.0)));\n\
         \x20   const __m128i kbc_f2i_{name}_upper_bits_{pc} = _mm_xor_si128(kbc_f2i_{name}_upper_{pc}, _mm_set1_epi32((int)0x80000000u));\n\
         \x20   const __m128i kbc_f2i_{name}_mask32_{pc} = _mm_srai_epi32(_mm256_cvttpd_epi32(kbc_f2i_{name}_high_mask_{pc}), 31);\n\
         \x20   const __m128i kbc_f2i_{name}_bits_{pc} = _mm_blendv_epi8(kbc_f2i_{name}_low_{pc}, kbc_f2i_{name}_upper_bits_{pc}, kbc_f2i_{name}_mask32_{pc});"
    )
    .unwrap();
}

fn emit_vector_f64_to_i64(output: &mut String, pc: usize, rd: usize, ra: usize, signed: bool) {
    writeln!(
        output,
        "    const __m256d kbc_f2i_input_{pc} = _mm256_loadu_pd((const double *)(const void *)vr[{ra}]);\n\
         \x20   const __m256d kbc_f2i_truncated_{pc} = _mm256_round_pd(kbc_f2i_input_{pc}, _MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC);"
    )
    .unwrap();
    if signed {
        writeln!(
            output,
            "    const __m256d kbc_f2i_magnitude_{pc} = _mm256_andnot_pd(_mm256_set1_pd(-0.0), kbc_f2i_truncated_{pc});"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "    const __m256d kbc_f2i_magnitude_{pc} = kbc_f2i_truncated_{pc};"
        )
        .unwrap();
    }
    writeln!(
        output,
        "    const __m256d kbc_f2i_high_double_{pc} = _mm256_round_pd(_mm256_mul_pd(kbc_f2i_magnitude_{pc}, _mm256_set1_pd(0.00000000023283064365386962890625)), _MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC);\n\
         \x20   const __m256d kbc_f2i_high_scaled_{pc} = _mm256_mul_pd(kbc_f2i_high_double_{pc}, _mm256_set1_pd(4294967296.0));\n\
         \x20   const __m256d kbc_f2i_low_double_{pc} = _mm256_sub_pd(kbc_f2i_magnitude_{pc}, kbc_f2i_high_scaled_{pc});"
    )
    .unwrap();
    emit_f64_to_u32_bits(output, pc, "high", &format!("kbc_f2i_high_double_{pc}"));
    emit_f64_to_u32_bits(output, pc, "low", &format!("kbc_f2i_low_double_{pc}"));
    writeln!(
        output,
        "    const __m256i kbc_f2i_high_qword_{pc} = _mm256_cvtepu32_epi64(kbc_f2i_high_bits_{pc});\n\
         \x20   const __m256i kbc_f2i_low_qword_{pc} = _mm256_cvtepu32_epi64(kbc_f2i_low_bits_{pc});\n\
         \x20   const __m256i kbc_f2i_magnitude_bits_{pc} = _mm256_or_si256(_mm256_slli_epi64(kbc_f2i_high_qword_{pc}, 32), kbc_f2i_low_qword_{pc});"
    )
    .unwrap();
    if signed {
        writeln!(
            output,
            "    const __m256d kbc_f2i_negative_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_setzero_pd(), _CMP_LT_OQ);\n\
             \x20   const __m256i kbc_f2i_negated_{pc} = _mm256_sub_epi64(_mm256_setzero_si256(), kbc_f2i_magnitude_bits_{pc});\n\
             \x20   const __m256i kbc_f2i_signed_{pc} = _mm256_blendv_epi8(kbc_f2i_magnitude_bits_{pc}, kbc_f2i_negated_{pc}, _mm256_castpd_si256(kbc_f2i_negative_{pc}));\n\
             \x20   const __m256d kbc_f2i_too_high_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_set1_pd(9223372036854775808.0), _CMP_GE_OQ);\n\
             \x20   const __m256d kbc_f2i_too_low_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_set1_pd(-9223372036854775808.0), _CMP_LE_OQ);\n\
             \x20   const __m256i kbc_f2i_high_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_signed_{pc}, _mm256_set1_epi64x(INT64_MAX), _mm256_castpd_si256(kbc_f2i_too_high_{pc}));\n\
             \x20   const __m256i kbc_f2i_low_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_high_clamped_{pc}, _mm256_set1_epi64x(INT64_MIN), _mm256_castpd_si256(kbc_f2i_too_low_{pc}));\n\
             \x20   const __m256d kbc_f2i_nan_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, kbc_f2i_input_{pc}, _CMP_UNORD_Q);"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_blendv_epi8(kbc_f2i_low_clamped_{pc}, _mm256_setzero_si256(), _mm256_castpd_si256(kbc_f2i_nan_{pc}))"
            ),
        );
    } else {
        writeln!(
            output,
            "    const __m256d kbc_f2i_nonpositive_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_setzero_pd(), _CMP_LE_OQ);\n\
             \x20   const __m256d kbc_f2i_too_high_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, _mm256_set1_pd(18446744073709551616.0), _CMP_GE_OQ);\n\
             \x20   const __m256i kbc_f2i_zero_clamped_{pc} = _mm256_andnot_si256(_mm256_castpd_si256(kbc_f2i_nonpositive_{pc}), kbc_f2i_magnitude_bits_{pc});\n\
             \x20   const __m256i kbc_f2i_high_clamped_{pc} = _mm256_blendv_epi8(kbc_f2i_zero_clamped_{pc}, _mm256_set1_epi64x(-1LL), _mm256_castpd_si256(kbc_f2i_too_high_{pc}));\n\
             \x20   const __m256d kbc_f2i_nan_{pc} = _mm256_cmp_pd(kbc_f2i_input_{pc}, kbc_f2i_input_{pc}, _CMP_UNORD_Q);"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!(
                "_mm256_blendv_epi8(kbc_f2i_high_clamped_{pc}, _mm256_setzero_si256(), _mm256_castpd_si256(kbc_f2i_nan_{pc}))"
            ),
        );
    }
}

fn emit_vector_widen_narrow(
    output: &mut String,
    pc: usize,
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
) -> Result<(), KbcError> {
    if opcode == 0x6A {
        if matches!(type4, 0..=5) {
            let source_width = if type4 <= 1 {
                1
            } else if type4 <= 3 {
                2
            } else {
                4
            };
            let intrinsic = match type4 {
                0 => "_mm256_cvtepi8_epi16",
                1 => "_mm256_cvtepu8_epi16",
                2 => "_mm256_cvtepi16_epi32",
                3 => "_mm256_cvtepu16_epi32",
                4 => "_mm256_cvtepi32_epi64",
                5 => "_mm256_cvtepu32_epi64",
                _ => unreachable!(),
            };
            let source = format!(
                "_mm_loadu_si128((const __m128i *)(const void *)(vr[{ra}] + {}u))",
                flags as usize * 16
            );
            emit_vector_store(output, rd, format!("{intrinsic}({source})"));
            let _ = source_width;
        } else if type4 == 8 {
            let source = format!(
                "_mm_loadu_ps((const float *)(const void *)(vr[{ra}] + {}u))",
                flags as usize * 16
            );
            writeln!(
                output,
                "    _mm256_storeu_pd((double *)(void *)vr[{rd}], _mm256_cvtps_pd({source}));"
            )
            .unwrap();
        } else {
            let mut scalar = String::new();
            emit_vector_widen_fp16_scalar(&mut scalar, pc, rd, ra, type4, flags);
            if matches!(type4, 0xA | 0xB) {
                emit_commented_scalar(output, &scalar);
                let source = format!(
                    "_mm_loadu_si128((const __m128i *)(const void *)(vr[{ra}] + {}u))",
                    flags as usize * 16
                );
                let widened = if type4 == 0xA {
                    format!("_mm256_castps_si256(_mm256_cvtph_ps({source}))")
                } else {
                    format!("_mm256_slli_epi32(_mm256_cvtepu16_epi32({source}), 16)")
                };
                emit_vector_store(output, rd, widened);
            } else {
                output.push_str(&scalar);
            }
        }
    } else {
        let width =
            vector_width(type4).ok_or_else(|| KbcError("invalid vector narrowing type".into()))?;
        if type4 == 9 {
            writeln!(
                output,
                "    const __m128 kbc_narrow_a_{pc} = _mm256_cvtpd_ps(_mm256_loadu_pd((const double *)(const void *)vr[{ra}]));\n\
                     \x20   const __m128 kbc_narrow_b_{pc} = _mm256_cvtpd_ps(_mm256_loadu_pd((const double *)(const void *)vr[{rb}]));\n\
                     \x20   __m256 kbc_narrow_out_{pc} = _mm256_castps128_ps256(kbc_narrow_a_{pc});\n\
                     \x20   kbc_narrow_out_{pc} = _mm256_insertf128_ps(kbc_narrow_out_{pc}, kbc_narrow_b_{pc}, 1);\n\
                     \x20   _mm256_storeu_ps((float *)(void *)vr[{rd}], kbc_narrow_out_{pc});"
            )
            .unwrap();
        } else if flags == 1 && type4 % 2 == 0 && matches!(type4, 2 | 4) {
            let pack = if type4 == 2 {
                "_mm256_packs_epi16"
            } else {
                "_mm256_packs_epi32"
            };
            let packed = format!("{pack}({}, {})", emit_vector_load(ra), emit_vector_load(rb));
            emit_vector_store(
                output,
                rd,
                format!("_mm256_permute4x64_epi64({packed}, _MM_SHUFFLE(3, 1, 2, 0))"),
            );
        } else if (2..=7).contains(&type4) {
            emit_vector_narrow_integer_avx2(output, pc, rd, ra, rb, type4, flags, width);
        } else if type4 == 8 && flags == 0 {
            emit_vector_narrow_f16(output, pc, rd, ra, rb);
        } else if type4 == 8 && flags == 1 {
            emit_vector_narrow_bf16(output, pc, rd, ra, rb);
        } else {
            emit_vector_narrow_scalar(output, pc, rd, ra, rb, type4, flags, width);
        }
    }
    Ok(())
}

fn emit_vector_narrow_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    width: usize,
) {
    let source_lanes = 32 / width;
    let dest_width = width / 2;
    let type_signed = type4 % 2 == 0;
    writeln!(
        output,
        "    uint8_t kbc_narrow_a_{pc}[32], kbc_narrow_b_{pc}[32], kbc_narrow_out_{pc}[32] = {{0}};\n\
             \x20   memcpy(kbc_narrow_a_{pc}, vr[{ra}], 32u);\n\
             \x20   memcpy(kbc_narrow_b_{pc}, vr[{rb}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {source_lanes}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_src_a_{pc} = kbc_vread(kbc_narrow_a_{pc}, kbc_lane_{pc}, {width}u);\n\
             \x20       const uint64_t kbc_src_b_{pc} = kbc_vread(kbc_narrow_b_{pc}, kbc_lane_{pc}, {width}u);\n\
             \x20       uint64_t kbc_dst_a_{pc}, kbc_dst_b_{pc};"
    )
    .unwrap();
    if type4 == 8 {
        let convert = if flags == 0 {
            "kbc_f32_to_f16"
        } else {
            "kbc_f32_to_bf16"
        };
        writeln!(
            output,
            "        kbc_dst_a_{pc} = {convert}(kbc_bits_f32((uint32_t)kbc_src_a_{pc}));\n\
                 \x20       kbc_dst_b_{pc} = {convert}(kbc_bits_f32((uint32_t)kbc_src_b_{pc}));"
        )
        .unwrap();
    } else if type4 == 9 {
        writeln!(
            output,
            "        const float kbc_fa_{pc} = (float)kbc_bits_f64(kbc_src_a_{pc});\n\
                 \x20       const float kbc_fb_{pc} = (float)kbc_bits_f64(kbc_src_b_{pc});\n\
                 \x20       uint32_t kbc_fabits_{pc}, kbc_fbbits_{pc};\n\
                 \x20       memcpy(&kbc_fabits_{pc}, &kbc_fa_{pc}, sizeof(kbc_fabits_{pc}));\n\
                 \x20       memcpy(&kbc_fbbits_{pc}, &kbc_fb_{pc}, sizeof(kbc_fbbits_{pc}));\n\
                 \x20       kbc_dst_a_{pc} = kbc_fabits_{pc}; kbc_dst_b_{pc} = kbc_fbbits_{pc};"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "        kbc_dst_a_{pc} = kbc_narrow_integer(kbc_src_a_{pc}, {}u, {}u, {type_signed}, {});\n\
                 \x20       kbc_dst_b_{pc} = kbc_narrow_integer(kbc_src_b_{pc}, {}u, {}u, {type_signed}, {});",
            width * 8,
            dest_width * 8,
            flags == 1,
            width * 8,
            dest_width * 8,
            flags == 1,
        )
        .unwrap();
    }
    writeln!(
        output,
        "        kbc_vwrite(kbc_narrow_out_{pc}, kbc_lane_{pc}, {dest_width}u, kbc_dst_a_{pc});\n\
             \x20       kbc_vwrite(kbc_narrow_out_{pc}, {source_lanes}u + kbc_lane_{pc}, {dest_width}u, kbc_dst_b_{pc});\n\
             \x20   }}\n\
             \x20   memcpy(vr[{rd}], kbc_narrow_out_{pc}, 32u);"
    )
    .unwrap();
}

fn emit_vector_narrow_integer_avx2(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    width: usize,
) {
    let mut scalar = String::new();
    emit_vector_narrow_scalar(&mut scalar, pc, rd, ra, rb, type4, flags, width);
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_narrow_a_{pc} = {};\n\
         \x20   const __m256i kbc_narrow_b_{pc} = {};",
        emit_vector_load(ra),
        emit_vector_load(rb)
    )
    .unwrap();

    if width == 2 {
        let (a, b) = if flags == 0 {
            (
                format!("_mm256_and_si256(kbc_narrow_a_{pc}, _mm256_set1_epi16(0x00ff))"),
                format!("_mm256_and_si256(kbc_narrow_b_{pc}, _mm256_set1_epi16(0x00ff))"),
            )
        } else {
            (
                format!("_mm256_min_epu16(kbc_narrow_a_{pc}, _mm256_set1_epi16(255))"),
                format!("_mm256_min_epu16(kbc_narrow_b_{pc}, _mm256_set1_epi16(255))"),
            )
        };
        writeln!(
            output,
            "    const __m256i kbc_narrow_a16_{pc} = {a};\n\
             \x20   const __m256i kbc_narrow_b16_{pc} = {b};\n\
             \x20   const __m256i kbc_narrow_packed_{pc} = _mm256_packus_epi16(kbc_narrow_a16_{pc}, kbc_narrow_b16_{pc});"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_permute4x64_epi64(kbc_narrow_packed_{pc}, _MM_SHUFFLE(3, 1, 2, 0))"),
        );
    } else if width == 4 {
        let (a, b) = if flags == 0 {
            (
                format!("_mm256_and_si256(kbc_narrow_a_{pc}, _mm256_set1_epi32(0xffff))"),
                format!("_mm256_and_si256(kbc_narrow_b_{pc}, _mm256_set1_epi32(0xffff))"),
            )
        } else {
            (
                format!("_mm256_min_epu32(kbc_narrow_a_{pc}, _mm256_set1_epi32(65535))"),
                format!("_mm256_min_epu32(kbc_narrow_b_{pc}, _mm256_set1_epi32(65535))"),
            )
        };
        writeln!(
            output,
            "    const __m256i kbc_narrow_a32_{pc} = {a};\n\
             \x20   const __m256i kbc_narrow_b32_{pc} = {b};\n\
             \x20   const __m256i kbc_narrow_packed_{pc} = _mm256_packus_epi32(kbc_narrow_a32_{pc}, kbc_narrow_b32_{pc});"
        )
        .unwrap();
        emit_vector_store(
            output,
            rd,
            format!("_mm256_permute4x64_epi64(kbc_narrow_packed_{pc}, _MM_SHUFFLE(3, 1, 2, 0))"),
        );
    } else {
        let signed = type4 % 2 == 0;
        if flags == 1 && signed {
            writeln!(
                output,
                "    const __m256i kbc_narrow_a_low_{pc} = _mm256_cmpgt_epi64(_mm256_set1_epi64x(INT32_MIN), kbc_narrow_a_{pc});\n\
                 \x20   const __m256i kbc_narrow_a_high_{pc} = _mm256_cmpgt_epi64(kbc_narrow_a_{pc}, _mm256_set1_epi64x(INT32_MAX));\n\
                 \x20   const __m256i kbc_narrow_b_low_{pc} = _mm256_cmpgt_epi64(_mm256_set1_epi64x(INT32_MIN), kbc_narrow_b_{pc});\n\
                 \x20   const __m256i kbc_narrow_b_high_{pc} = _mm256_cmpgt_epi64(kbc_narrow_b_{pc}, _mm256_set1_epi64x(INT32_MAX));\n\
                 \x20   const __m256i kbc_narrow_a_clamped_{pc} = _mm256_blendv_epi8(_mm256_blendv_epi8(kbc_narrow_a_{pc}, _mm256_set1_epi64x(INT32_MIN), kbc_narrow_a_low_{pc}), _mm256_set1_epi64x(INT32_MAX), kbc_narrow_a_high_{pc});\n\
                 \x20   const __m256i kbc_narrow_b_clamped_{pc} = _mm256_blendv_epi8(_mm256_blendv_epi8(kbc_narrow_b_{pc}, _mm256_set1_epi64x(INT32_MIN), kbc_narrow_b_low_{pc}), _mm256_set1_epi64x(INT32_MAX), kbc_narrow_b_high_{pc});"
            )
            .unwrap();
        } else if flags == 1 {
            let sign = "_mm256_set1_epi64x((long long)UINT64_C(0x8000000000000000))";
            writeln!(
                output,
                "    const __m256i kbc_narrow_sign_{pc} = {sign};\n\
                 \x20   const __m256i kbc_narrow_limit_{pc} = _mm256_set1_epi64x(4294967295LL);\n\
                 \x20   const __m256i kbc_narrow_over_a_{pc} = _mm256_cmpgt_epi64(_mm256_xor_si256(kbc_narrow_a_{pc}, kbc_narrow_sign_{pc}), _mm256_xor_si256(kbc_narrow_limit_{pc}, kbc_narrow_sign_{pc}));\n\
                 \x20   const __m256i kbc_narrow_over_b_{pc} = _mm256_cmpgt_epi64(_mm256_xor_si256(kbc_narrow_b_{pc}, kbc_narrow_sign_{pc}), _mm256_xor_si256(kbc_narrow_limit_{pc}, kbc_narrow_sign_{pc}));\n\
                 \x20   const __m256i kbc_narrow_a_clamped_{pc} = _mm256_blendv_epi8(kbc_narrow_a_{pc}, kbc_narrow_limit_{pc}, kbc_narrow_over_a_{pc});\n\
                 \x20   const __m256i kbc_narrow_b_clamped_{pc} = _mm256_blendv_epi8(kbc_narrow_b_{pc}, kbc_narrow_limit_{pc}, kbc_narrow_over_b_{pc});"
            )
            .unwrap();
        } else {
            writeln!(
                output,
                "    const __m256i kbc_narrow_a_clamped_{pc} = kbc_narrow_a_{pc};\n\
                 \x20   const __m256i kbc_narrow_b_clamped_{pc} = kbc_narrow_b_{pc};"
            )
            .unwrap();
        }
        writeln!(
            output,
            "    const __m256i kbc_narrow_a_words_{pc} = _mm256_permutevar8x32_epi32(kbc_narrow_a_clamped_{pc}, _mm256_setr_epi32(0, 2, 4, 6, 0, 2, 4, 6));\n\
             \x20   const __m256i kbc_narrow_b_words_{pc} = _mm256_permutevar8x32_epi32(kbc_narrow_b_clamped_{pc}, _mm256_setr_epi32(0, 2, 4, 6, 0, 2, 4, 6));\n\
             \x20   __m256i kbc_narrow_out_{pc} = _mm256_castsi128_si256(_mm256_castsi256_si128(kbc_narrow_a_words_{pc}));\n\
             \x20   kbc_narrow_out_{pc} = _mm256_inserti128_si256(kbc_narrow_out_{pc}, _mm256_castsi256_si128(kbc_narrow_b_words_{pc}), 1);"
        )
        .unwrap();
        emit_vector_store(output, rd, format!("kbc_narrow_out_{pc}"));
    }
}

fn emit_vector_narrow_fp_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    convert: &str,
) {
    writeln!(
        output,
        "    uint8_t kbc_narrow_a_{pc}[32], kbc_narrow_b_{pc}[32], kbc_narrow_out_{pc}[32] = {{0}};\n\
         \x20   memcpy(kbc_narrow_a_{pc}, vr[{ra}], 32u);\n\
         \x20   memcpy(kbc_narrow_b_{pc}, vr[{rb}], 32u);\n\
         \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < 8u; ++kbc_lane_{pc}) {{\n\
         \x20       const uint32_t kbc_bits_a_{pc} = (uint32_t)kbc_vread(kbc_narrow_a_{pc}, kbc_lane_{pc}, 4u);\n\
         \x20       const uint32_t kbc_bits_b_{pc} = (uint32_t)kbc_vread(kbc_narrow_b_{pc}, kbc_lane_{pc}, 4u);\n\
         \x20       const uint16_t kbc_narrow_a_value_{pc} = {convert}(kbc_bits_f32(kbc_bits_a_{pc}));\n\
         \x20       const uint16_t kbc_narrow_b_value_{pc} = {convert}(kbc_bits_f32(kbc_bits_b_{pc}));\n\
         \x20       kbc_vwrite(kbc_narrow_out_{pc}, kbc_lane_{pc}, 2u, kbc_narrow_a_value_{pc});\n\
         \x20       kbc_vwrite(kbc_narrow_out_{pc}, 8u + kbc_lane_{pc}, 2u, kbc_narrow_b_value_{pc});\n\
         \x20   }}\n\
         \x20   memcpy(vr[{rd}], kbc_narrow_out_{pc}, 32u);"
    )
    .unwrap();
}

fn emit_vector_narrow_f16(output: &mut String, pc: usize, rd: usize, ra: usize, rb: usize) {
    let mut scalar = String::new();
    emit_vector_narrow_fp_scalar(&mut scalar, pc, rd, ra, rb, "kbc_f32_to_f16");
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m128i kbc_narrow_f16_a_{pc} = _mm256_cvtps_ph(\n\
         \x20       _mm256_loadu_ps((const float *)(const void *)vr[{ra}]),\n\
         \x20       _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC);\n\
         \x20   const __m128i kbc_narrow_f16_b_{pc} = _mm256_cvtps_ph(\n\
         \x20       _mm256_loadu_ps((const float *)(const void *)vr[{rb}]),\n\
         \x20       _MM_FROUND_TO_NEAREST_INT | _MM_FROUND_NO_EXC);\n\
         \x20   __m256i kbc_narrow_f16_out_{pc} = _mm256_castsi128_si256(kbc_narrow_f16_a_{pc});\n\
         \x20   kbc_narrow_f16_out_{pc} = _mm256_inserti128_si256(kbc_narrow_f16_out_{pc}, kbc_narrow_f16_b_{pc}, 1);"
    )
    .unwrap();
    emit_vector_store(output, rd, format!("kbc_narrow_f16_out_{pc}"));
}

fn emit_vector_narrow_bf16(output: &mut String, pc: usize, rd: usize, ra: usize, rb: usize) {
    let mut scalar = String::new();
    emit_vector_narrow_fp_scalar(&mut scalar, pc, rd, ra, rb, "kbc_f32_to_bf16");
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_bf16_a_bits_{pc} = {};\n\
         \x20   const __m256i kbc_bf16_b_bits_{pc} = {};",
        emit_vector_load(ra),
        emit_vector_load(rb)
    )
    .unwrap();
    for side in ["a", "b"] {
        writeln!(
            output,
            "    const __m256i kbc_bf16_{side}_abs_{pc} = _mm256_and_si256(kbc_bf16_{side}_bits_{pc}, _mm256_set1_epi32(0x7fffffff));\n\
             \x20   const __m256i kbc_bf16_{side}_nan_{pc} = _mm256_cmpgt_epi32(kbc_bf16_{side}_abs_{pc}, _mm256_set1_epi32(0x7f800000));\n\
             \x20   const __m256i kbc_bf16_{side}_bias_{pc} = _mm256_add_epi32(_mm256_set1_epi32(0x7fff), _mm256_and_si256(_mm256_srli_epi32(kbc_bf16_{side}_bits_{pc}, 16), _mm256_set1_epi32(1)));\n\
             \x20   const __m256i kbc_bf16_{side}_rounded_{pc} = _mm256_srli_epi32(_mm256_add_epi32(kbc_bf16_{side}_bits_{pc}, kbc_bf16_{side}_bias_{pc}), 16);\n\
             \x20   const __m256i kbc_bf16_{side}_nan_value_{pc} = _mm256_or_si256(_mm256_srli_epi32(kbc_bf16_{side}_bits_{pc}, 16), _mm256_set1_epi32(0x40));\n\
             \x20   const __m256i kbc_bf16_{side}_value_{pc} = _mm256_blendv_epi8(kbc_bf16_{side}_rounded_{pc}, kbc_bf16_{side}_nan_value_{pc}, kbc_bf16_{side}_nan_{pc});\n\
             \x20   const __m256i kbc_bf16_{side}_centered_{pc} = _mm256_sub_epi32(kbc_bf16_{side}_value_{pc}, _mm256_set1_epi32(32768));"
        )
        .unwrap();
    }
    writeln!(
        output,
        "    const __m256i kbc_bf16_packed_{pc} = _mm256_packs_epi32(kbc_bf16_a_centered_{pc}, kbc_bf16_b_centered_{pc});\n\
         \x20   const __m256i kbc_bf16_ordered_{pc} = _mm256_permute4x64_epi64(kbc_bf16_packed_{pc}, _MM_SHUFFLE(3, 1, 2, 0));"
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_xor_si256(kbc_bf16_ordered_{pc}, _mm256_set1_epi16(INT16_MIN))"),
    );
}

fn emit_vector_widen_fp16_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    type4: u8,
    flags: u8,
) {
    writeln!(
        output,
        "    uint8_t kbc_widen_source_{pc}[32]; memcpy(kbc_widen_source_{pc}, vr[{ra}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < 8u; ++kbc_lane_{pc}) {{\n\
             \x20       const unsigned kbc_source_lane_{pc} = {}u * 8u + kbc_lane_{pc};\n\
             \x20       const uint16_t kbc_half_{pc} = (uint16_t)kbc_vread(kbc_widen_source_{pc}, kbc_source_lane_{pc}, 2u);\n\
             \x20       const float kbc_float_{pc} = {};\n\
             \x20       uint32_t kbc_bits_{pc}; memcpy(&kbc_bits_{pc}, &kbc_float_{pc}, sizeof(kbc_bits_{pc}));\n\
             \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, 4u, kbc_bits_{pc});\n\
             \x20   }}",
        flags,
        if type4 == 0xA {
            format!("kbc_f16_to_f32(kbc_half_{pc})")
        } else {
            format!("kbc_bf16_to_f32(kbc_half_{pc})")
        }
    )
    .unwrap();
}

fn emit_vector_average_fallback(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    width: usize,
) {
    let signed = type4 % 2 == 0;
    let expression = if signed {
        format!(
            "((__int128)kbc_vsign(kbc_a_{pc}, {}u) + (__int128)kbc_vsign(kbc_b_{pc}, {}u))",
            width * 8,
            width * 8
        )
    } else {
        format!("((__uint128_t)kbc_a_{pc} + (__uint128_t)kbc_b_{pc})")
    };
    let value = if signed {
        format!("(uint64_t)(kbc_sum_{pc} >= 0 ? (kbc_sum_{pc} + 1) / 2 : kbc_sum_{pc} / 2)")
    } else {
        format!("(uint64_t)((kbc_sum_{pc} >> 1) + (kbc_sum_{pc} & 1))")
    };
    writeln!(
        output,
        "    for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {}u; ++kbc_lane_{pc}) {{\n\
             \x20       const uint64_t kbc_a_{pc} = kbc_vread(vr[{ra}], kbc_lane_{pc}, {width}u);\n\
             \x20       const uint64_t kbc_b_{pc} = kbc_vread(vr[{rb}], kbc_lane_{pc}, {width}u);\n\
             \x20       const {} kbc_sum_{pc} = {expression};\n\
             \x20       kbc_vwrite(vr[{rd}], kbc_lane_{pc}, {width}u, {value} & kbc_vmask({width}u));\n\
             \x20   }}",
        32 / width,
        if signed { "__int128" } else { "__uint128_t" }
    )
    .unwrap();
}

fn emit_vector_average_avx2(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    width: usize,
) {
    let signed = type4 % 2 == 0;
    let suffix = if width == 4 { "epi32" } else { "epi64" };
    let one = if width == 4 {
        "_mm256_set1_epi32(1)"
    } else {
        "_mm256_set1_epi64x(1)"
    };
    let shift = if signed && width == 4 {
        format!("_mm256_srai_epi32(kbc_average_xor_{pc}, 1)")
    } else if signed {
        format!(
            "_mm256_or_si256(_mm256_srli_epi64(kbc_average_xor_{pc}, 1), _mm256_and_si256(_mm256_cmpgt_epi64(_mm256_setzero_si256(), kbc_average_xor_{pc}), _mm256_set1_epi64x(INT64_MIN)))"
        )
    } else if width == 4 {
        format!("_mm256_srli_epi32(kbc_average_xor_{pc}, 1)")
    } else {
        format!("_mm256_srli_epi64(kbc_average_xor_{pc}, 1)")
    };
    let mut scalar = String::new();
    emit_vector_average_fallback(&mut scalar, pc, rd, ra, rb, type4, width);
    emit_commented_scalar(output, &scalar);
    writeln!(
        output,
        "    const __m256i kbc_average_a_{pc} = {};\n\
         \x20   const __m256i kbc_average_b_{pc} = {};\n\
         \x20   const __m256i kbc_average_xor_{pc} = _mm256_xor_si256(kbc_average_a_{pc}, kbc_average_b_{pc});\n\
         \x20   const __m256i kbc_average_floor_{pc} = _mm256_add_{suffix}(\n\
         \x20       _mm256_and_si256(kbc_average_a_{pc}, kbc_average_b_{pc}), {shift});\n\
         \x20   const __m256i kbc_average_odd_{pc} = _mm256_and_si256(kbc_average_xor_{pc}, {one});",
        emit_vector_load(ra),
        emit_vector_load(rb),
    )
    .unwrap();
    emit_vector_store(
        output,
        rd,
        format!("_mm256_add_{suffix}(kbc_average_floor_{pc}, kbc_average_odd_{pc})"),
    );
}

fn emit_vector_gather(
    output: &mut String,
    pc: usize,
    rd: usize,
    base_reg: usize,
    index_reg: usize,
    type4: u8,
    flags: u8,
) -> Result<(), KbcError> {
    let width = vector_width(type4).ok_or_else(|| KbcError("invalid vector gather type".into()))?;
    let lanes = 32 / width;
    let scale = flags & 3;
    let masked = flags & 4 != 0;
    let unsigned_index = flags & 8 != 0;
    emit_vector_gather_scalar(
        output,
        pc,
        rd,
        base_reg,
        index_reg,
        width,
        lanes,
        scale,
        masked,
        unsigned_index,
    );
    Ok(())
}

fn emit_vector_gather_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    base_reg: usize,
    index_reg: usize,
    width: usize,
    lanes: usize,
    scale: u8,
    masked: bool,
    unsigned_index: bool,
) {
    writeln!(
        output,
        "    uint8_t kbc_gather_indices_{pc}[32], kbc_gather_result_{pc}[32] = {{0}};\n\
             \x20   memcpy(kbc_gather_indices_{pc}, vr[{index_reg}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < {lanes}u; ++kbc_lane_{pc}) {{\n\
             \x20       const unsigned kbc_offset_{pc} = kbc_lane_{pc} * {width}u;\n\
             \x20       if ({}) {{\n\
             \x20           const uint64_t kbc_index_{pc} = kbc_vread(kbc_gather_indices_{pc}, kbc_lane_{pc}, {width}u);\n\
             \x20           const uint64_t kbc_addr_{pc} = kbc_vgather_address(r[{base_reg}], kbc_index_{pc}, {width}u, {scale}u, {unsigned_index});\n\
             \x20           memcpy(kbc_gather_result_{pc} + kbc_offset_{pc}, kbc_read_ptr(kbc_addr_{pc}, {width}u), {width}u);\n\
             \x20       }}\n\
             \x20   }}\n\
             \x20   memcpy(vr[{rd}], kbc_gather_result_{pc}, 32u);",
        if masked {
            format!("vr[14][kbc_offset_{pc}] != 0")
        } else {
            "true".to_owned()
        }
    )
    .unwrap();
}

fn emit_vector_dot4(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    flags: u8,
) -> Result<(), KbcError> {
    let mode = flags & 3;
    let mut scalar = String::new();
    emit_vector_dot4_scalar(&mut scalar, pc, rd, ra, rb, rc, flags)?;
    output.push_str("    /* Scalar fallback retained for reference:\n");
    for line in scalar.lines() {
        writeln!(output, "     * {line}").unwrap();
    }
    output.push_str("     */\n");

    let extend_a = if mode == 0 {
        "_mm256_cvtepi8_epi16"
    } else {
        "_mm256_cvtepu8_epi16"
    };
    let extend_b = if mode == 1 {
        "_mm256_cvtepu8_epi16"
    } else {
        "_mm256_cvtepi8_epi16"
    };
    writeln!(
        output,
        "    const __m256i kbc_dot_a_{pc} = {};\n\
         \x20   const __m256i kbc_dot_b_{pc} = {};\n\
         \x20   const __m256i kbc_dot_c_{pc} = {};\n\
         \x20   const __m128i kbc_dot_a_lo_{pc} = _mm256_castsi256_si128(kbc_dot_a_{pc});\n\
         \x20   const __m128i kbc_dot_a_hi_{pc} = _mm256_extracti128_si256(kbc_dot_a_{pc}, 1);\n\
         \x20   const __m128i kbc_dot_b_lo_{pc} = _mm256_castsi256_si128(kbc_dot_b_{pc});\n\
         \x20   const __m128i kbc_dot_b_hi_{pc} = _mm256_extracti128_si256(kbc_dot_b_{pc}, 1);\n\
         \x20   const __m256i kbc_dot_a_lo16_{pc} = {extend_a}(kbc_dot_a_lo_{pc});\n\
         \x20   const __m256i kbc_dot_a_hi16_{pc} = {extend_a}(kbc_dot_a_hi_{pc});\n\
         \x20   const __m256i kbc_dot_b_lo16_{pc} = {extend_b}(kbc_dot_b_lo_{pc});\n\
         \x20   const __m256i kbc_dot_b_hi16_{pc} = {extend_b}(kbc_dot_b_hi_{pc});\n\
         \x20   const __m256i kbc_dot_raw_lo_{pc} = _mm256_mullo_epi16(kbc_dot_a_lo16_{pc}, kbc_dot_b_lo16_{pc});\n\
         \x20   const __m256i kbc_dot_raw_hi_{pc} = _mm256_mullo_epi16(kbc_dot_a_hi16_{pc}, kbc_dot_b_hi16_{pc});",
        emit_vector_load(ra),
        emit_vector_load(rb),
        emit_vector_load(rc),
    )
    .unwrap();
    if mode == 1 {
        writeln!(
            output,
            "    const __m256i kbc_dot_products_lo_{pc} = _mm256_xor_si256(kbc_dot_raw_lo_{pc}, _mm256_set1_epi16(INT16_MIN));\n\
             \x20   const __m256i kbc_dot_products_hi_{pc} = _mm256_xor_si256(kbc_dot_raw_hi_{pc}, _mm256_set1_epi16(INT16_MIN));"
        )
        .unwrap();
    } else {
        writeln!(
            output,
            "    const __m256i kbc_dot_products_lo_{pc} = kbc_dot_raw_lo_{pc};\n\
             \x20   const __m256i kbc_dot_products_hi_{pc} = kbc_dot_raw_hi_{pc};"
        )
        .unwrap();
    }
    writeln!(
        output,
        "    const __m256i kbc_dot_pairs_lo_{pc} = _mm256_madd_epi16(kbc_dot_products_lo_{pc}, _mm256_set1_epi16(1));\n\
         \x20   const __m256i kbc_dot_pairs_hi_{pc} = _mm256_madd_epi16(kbc_dot_products_hi_{pc}, _mm256_set1_epi16(1));\n\
         \x20   const __m256i kbc_dot_sums_lo_{pc} = _mm256_hadd_epi32(kbc_dot_pairs_lo_{pc}, kbc_dot_pairs_lo_{pc});\n\
         \x20   const __m256i kbc_dot_sums_hi_{pc} = _mm256_hadd_epi32(kbc_dot_pairs_hi_{pc}, kbc_dot_pairs_hi_{pc});\n\
         \x20   const __m256i kbc_dot_lanes_lo_{pc} = _mm256_permutevar8x32_epi32(kbc_dot_sums_lo_{pc}, _mm256_setr_epi32(0, 1, 4, 5, 0, 1, 4, 5));\n\
         \x20   const __m256i kbc_dot_lanes_hi_{pc} = _mm256_permutevar8x32_epi32(kbc_dot_sums_hi_{pc}, _mm256_setr_epi32(0, 1, 4, 5, 0, 1, 4, 5));\n\
         \x20   const __m256i kbc_dot_vector_{pc} = _mm256_permute2x128_si256(kbc_dot_lanes_lo_{pc}, kbc_dot_lanes_hi_{pc}, 0x20);"
    )
    .unwrap();
    if mode == 1 {
        output.push_str("    const __m256i kbc_dot_corrected_");
        write!(
            output,
            "{pc} = _mm256_add_epi32(kbc_dot_vector_{pc}, _mm256_set1_epi32(131072));\n"
        )
        .unwrap();
    }
    let dot = if mode == 1 {
        format!("kbc_dot_corrected_{pc}")
    } else {
        format!("kbc_dot_vector_{pc}")
    };
    writeln!(
        output,
        "    const __m256i kbc_dot_acc_{pc} = _mm256_add_epi32(kbc_dot_c_{pc}, {dot});"
    )
    .unwrap();
    if flags & 4 != 0 {
        if mode == 1 {
            writeln!(
                output,
                "    const __m256i kbc_dot_unsigned_sign_{pc} = _mm256_set1_epi32((int)0x80000000u);\n\
                 \x20   const __m256i kbc_dot_overflow_{pc} = _mm256_cmpgt_epi32(\n\
                 \x20       _mm256_xor_si256(kbc_dot_c_{pc}, kbc_dot_unsigned_sign_{pc}),\n\
                 \x20       _mm256_xor_si256(kbc_dot_acc_{pc}, kbc_dot_unsigned_sign_{pc}));\n\
                 \x20   const __m256i kbc_dot_result_{pc} = _mm256_blendv_epi8(kbc_dot_acc_{pc}, _mm256_set1_epi32(-1), kbc_dot_overflow_{pc});"
            )
            .unwrap();
        } else {
            writeln!(
                output,
                "    const __m256i kbc_dot_overflow_bits_{pc} = _mm256_and_si256(\n\
                 \x20       _mm256_xor_si256(kbc_dot_c_{pc}, kbc_dot_acc_{pc}),\n\
                 \x20       _mm256_xor_si256({dot}, kbc_dot_acc_{pc}));\n\
                 \x20   const __m256i kbc_dot_overflow_{pc} = _mm256_cmpgt_epi32(_mm256_setzero_si256(), kbc_dot_overflow_bits_{pc});\n\
                 \x20   const __m256i kbc_dot_limit_{pc} = _mm256_blendv_epi8(_mm256_set1_epi32(INT32_MAX), _mm256_set1_epi32(INT32_MIN), _mm256_srai_epi32(kbc_dot_c_{pc}, 31));\n\
                 \x20   const __m256i kbc_dot_result_{pc} = _mm256_blendv_epi8(kbc_dot_acc_{pc}, kbc_dot_limit_{pc}, kbc_dot_overflow_{pc});"
            )
            .unwrap();
        }
        emit_vector_store(output, rd, format!("kbc_dot_result_{pc}"));
    } else {
        emit_vector_store(output, rd, format!("kbc_dot_acc_{pc}"));
    }
    Ok(())
}

fn emit_vector_dot4_scalar(
    output: &mut String,
    pc: usize,
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    flags: u8,
) -> Result<(), KbcError> {
    let mode = flags & 3;
    if mode > 2 || flags & !7 != 0 {
        return Err(KbcError("invalid vdot4 flags".into()));
    }
    writeln!(
        output,
        "    uint8_t kbc_dot_a_{pc}[32], kbc_dot_b_{pc}[32], kbc_dot_c_{pc}[32], kbc_dot_out_{pc}[32] = {{0}};\n\
             \x20   memcpy(kbc_dot_a_{pc}, vr[{ra}], 32u); memcpy(kbc_dot_b_{pc}, vr[{rb}], 32u); memcpy(kbc_dot_c_{pc}, vr[{rc}], 32u);\n\
             \x20   for (unsigned kbc_lane_{pc} = 0; kbc_lane_{pc} < 8u; ++kbc_lane_{pc}) {{\n\
             \x20       const unsigned kbc_offset_{pc} = kbc_lane_{pc} * 4u;\n\
             \x20       uint32_t kbc_acc_{pc}; memcpy(&kbc_acc_{pc}, kbc_dot_c_{pc} + kbc_offset_{pc}, 4u);"
    )
    .unwrap();
    if mode == 1 {
        writeln!(
            output,
            "        uint64_t kbc_sum_{pc} = kbc_acc_{pc};\n\
                 \x20       for (unsigned kbc_byte_{pc} = 0; kbc_byte_{pc} < 4u; ++kbc_byte_{pc}) {{\n\
                 \x20           kbc_sum_{pc} += (uint64_t)kbc_dot_a_{pc}[kbc_offset_{pc} + kbc_byte_{pc}] * (uint64_t)kbc_dot_b_{pc}[kbc_offset_{pc} + kbc_byte_{pc}];\n\
                 \x20       }}\n\
                 \x20       uint32_t kbc_result_{pc} = (uint32_t)kbc_sum_{pc};"
        )
        .unwrap();
        if flags & 4 != 0 {
            output.push_str("        if (kbc_sum_");
            write!(output, "{pc} > UINT32_MAX) kbc_result_{pc} = UINT32_MAX;\n").unwrap();
        }
    } else {
        writeln!(
            output,
            "        int64_t kbc_sum_{pc} = (int32_t)kbc_acc_{pc};\n\
                 \x20       for (unsigned kbc_byte_{pc} = 0; kbc_byte_{pc} < 4u; ++kbc_byte_{pc}) {{\n\
                 \x20           const int64_t kbc_a_{pc} = {};\n\
                 \x20           const int64_t kbc_b_{pc} = (int8_t)kbc_dot_b_{pc}[kbc_offset_{pc} + kbc_byte_{pc}];\n\
                 \x20           kbc_sum_{pc} += kbc_a_{pc} * kbc_b_{pc};\n\
                 \x20       }}",
            if mode == 0 {
                format!("(int8_t)kbc_dot_a_{pc}[kbc_offset_{pc} + kbc_byte_{pc}]")
            } else {
                format!("(int64_t)kbc_dot_a_{pc}[kbc_offset_{pc} + kbc_byte_{pc}]")
            }
        )
        .unwrap();
        if flags & 4 != 0 {
            writeln!(
                output,
                "        if (kbc_sum_{pc} < INT32_MIN) kbc_sum_{pc} = INT32_MIN;\n\
                     \x20       if (kbc_sum_{pc} > INT32_MAX) kbc_sum_{pc} = INT32_MAX;"
            )
            .unwrap();
        }
        writeln!(
            output,
            "        const uint32_t kbc_result_{pc} = (uint32_t)kbc_sum_{pc};"
        )
        .unwrap();
    }
    writeln!(
        output,
        "        memcpy(kbc_dot_out_{pc} + kbc_offset_{pc}, &kbc_result_{pc}, 4u);\n\
             \x20   }}\n\
             \x20   memcpy(vr[{rd}], kbc_dot_out_{pc}, 32u);"
    )
    .unwrap();
    Ok(())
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

fn sign_extend(value: u32, bits: u32) -> i64 {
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

fn unsupported(function: usize, pc: usize, opcode: u8, detail: &str) -> KbcError {
    KbcError(format!(
        "AOT AVX2 C backend does not support {detail} (function {function}, instruction {pc}, opcode 0x{opcode:02X})"
    ))
}
