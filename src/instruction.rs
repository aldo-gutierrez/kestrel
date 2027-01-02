pub(crate) mod mnemonic {
    macro_rules! define {
        ($($name:ident = $value:literal,)*) => {
            $(pub(crate) const $name: &str = $value;)*
        };
    }

    define! {
        NOP = "nop",
        RET = "ret",
        PAUSE = "pause",
        TRAP = "trap",
        JMP = "jmp",
        BRANCH = "br",
        BRANCH_ZERO = "br.z",
        BRANCH_NONZERO = "br.nz",
        BRANCH_FLOAT = "br.f",
        CALL = "call",
        CALL_TAIL = "call.tail",
        CALL_INDIRECT = "call.ind",
        CALL_INDIRECT_TAIL = "call.ind.tail",
        CALL_FFI = "call.ffi",
        SELECT = "select",
        BRANCH_TABLE = "br.table",
        MOVE = "mov",
        ADD_IMMEDIATE = "addi",
        ADD = "add",
        SUBTRACT = "sub",
        MULTIPLY = "mul",
        MULTIPLY_HIGH_SIGNED = "mulh.s",
        MULTIPLY_HIGH_UNSIGNED = "mulh.u",
        DIVIDE_SIGNED = "div.s",
        DIVIDE_UNSIGNED = "div.u",
        REMAINDER_SIGNED = "rem.s",
        REMAINDER_UNSIGNED = "rem.u",
        AND = "and",
        OR = "or",
        XOR = "xor",
        NOT = "not",
        SHIFT_LEFT = "shl",
        SHIFT_RIGHT_UNSIGNED = "shr.u",
        SHIFT_RIGHT_SIGNED = "shr.s",
        ROTATE_LEFT = "rol",
        ROTATE_RIGHT = "ror",
        SHIFT_LEFT_IMMEDIATE = "shli",
        SHIFT_RIGHT_IMMEDIATE_UNSIGNED = "shri.u",
        SHIFT_RIGHT_IMMEDIATE_SIGNED = "shri.s",
        AND_IMMEDIATE = "andi",
        OR_IMMEDIATE = "ori",
        XOR_IMMEDIATE = "xori",
        BIT_COUNT_LEADING_ZERO = "clz",
        BIT_COUNT_TRAILING_ZERO = "ctz",
        BIT_COUNT_POPULATION = "popcnt",
        PEXT = "pext",
        PDEP = "pdep",
        LOAD = "ld",
        STORE = "st",
        LOAD_CONSTANT = "ld.const",
        LEA = "lea",
        VECTOR_LOAD = "vload",
        VECTOR_LOAD_ALIGNED = "vload.a",
        VECTOR_STORE = "vstore",
        VECTOR_STORE_ALIGNED = "vstore.a",
        VECTOR_LOAD_CONSTANT = "vload.const",
        VECTOR_LOAD_MASKED = "vload.masked",
        VECTOR_STORE_MASKED = "vstore.masked",
        PREFETCH = "prefetch",
        VECTOR_MOVE = "vmov",
        VECTOR_AND = "vand",
        VECTOR_OR = "vor",
        VECTOR_XOR = "vxor",
        VECTOR_NOT = "vnot",
        VECTOR_MASK_NOT = "vmask.not",
        VECTOR_SHUFFLE = "vshuffle128.b",
        VECTOR_SHUFFLE_STRICT = "vshuffle128.b.strict",
        VECTOR_SHUFFLE_RELAXED = "vshuffle128.b.relaxed",
        LEA_GLOBAL = "lea.global",
        LEA_FUNCTION = "lea.func",
        TLS_ADDRESS = "tls.addr",
        EXCEPTION_THROW = "eh.throw",
        EXCEPTION_THROW_REFERENCE = "eh.throw.ref",
        EXCEPTION_DROP = "eh.drop",
        BRANCH_CONDITION = "br.",
        SET_CONDITION = "set.",
        SIGN_EXTEND = "sext",
        ZERO_EXTEND = "zext",
        SIGN_EXTEND_TYPED = "sext.",
        ZERO_EXTEND_TYPED = "zext.",
        BITCAST_GPR_TO_VECTOR = "bitcast.g2v",
        BITCAST_VECTOR_TO_GPR = "bitcast.v2g",
        LOAD_INDEXED = "ld.idx",
        STORE_INDEXED = "st.idx",
        LOAD_INDEXED_TYPED = "ld.idx.",
        STORE_INDEXED_TYPED = "st.idx.",
        LOAD_TYPED = "ld.",
        STORE_TYPED = "st.",
        VECTOR_LOAD_MASKED_TYPED = "vload.masked.",
        VECTOR_STORE_MASKED_TYPED = "vstore.masked.",
        VECTOR_ZIP_TYPED = "vzip.",
        VECTOR_UNZIP_TYPED = "vunzip.",
        VECTOR_MASK_TYPED = "vmask.",
        CONVERT_INT_TO_FLOAT_TYPED = "cvt.i2f.",
        CONVERT_FLOAT_TO_INT_TYPED = "cvt.f2i.sat.",
        CONVERT_FLOAT_TO_FLOAT_TYPED = "cvt.f2f.",
        ATOMIC = "atomic",
        BYTE_SWAP = "bswap",
        ALU_OVERFLOW = "alu.ovf",
        FLOAT_ADD = "fadd",
        FLOAT_SUBTRACT = "fsub",
        FLOAT_MULTIPLY = "fmul",
        FLOAT_DIVIDE = "fdiv",
        FLOAT_COPY_SIGN = "fcopysign",
        FLOAT_MIN = "fmin",
        FLOAT_MAX = "fmax",
        FLOAT_MULTIPLY_ADD = "fmadd",
        FLOAT_MULTIPLY_SUBTRACT = "fmsub",
        FLOAT_NEGATIVE_MULTIPLY_ADD = "fnmadd",
        FLOAT_NEGATIVE_MULTIPLY_SUBTRACT = "fnmsub",
        VECTOR_FLOAT_MULTIPLY_ADD = "vfmadd",
        VECTOR_FLOAT_MULTIPLY_SUBTRACT = "vfmsub",
        VECTOR_FLOAT_NEGATIVE_MULTIPLY_ADD = "vfnmadd",
        VECTOR_FLOAT_NEGATIVE_MULTIPLY_SUBTRACT = "vfnmsub",
        FLOAT_SQRT = "fsqrt",
        FLOAT_ABS = "fabs",
        FLOAT_NEGATE = "fneg",
        VECTOR_FLOAT_SQRT = "vfsqrt",
        VECTOR_ABS = "vabs",
        VECTOR_NEGATE = "vneg",
        FLOAT_ROUND = "fround",
        VECTOR_FLOAT_ROUND = "vfround",
        FLOAT_SET_CONDITION = "fset",
        FLOAT_SELECT = "fselect",
        CONVERT_INT_TO_FLOAT = "cvt.i2f",
        CONVERT_FLOAT_TO_INT = "cvt.f2i.sat",
        CONVERT_FLOAT_TO_FLOAT = "cvt.f2f",
        CONVERT_FLOAT_TO_GPR = "gpr.f64",
        FLOAT_GPR = "f32.gpr",
        CRC32C = "crc32c",
        VECTOR_ADD = "vadd",
        VECTOR_SUBTRACT = "vsub",
        VECTOR_MULTIPLY = "vmul",
        VECTOR_FLOAT_DIVIDE = "vfdiv",
        VECTOR_MIN = "vmin",
        VECTOR_MAX = "vmax",
        VECTOR_SELECT = "vselect",
        VECTOR_PERMUTE = "vpermute",
        VECTOR_AVERAGE = "vavg",
        VECTOR_SHIFT = "vshift",
        VECTOR_COMPARE = "vcmp",
        VECTOR_TAIL_MASK = "vtail.mask",
        VECTOR_MASK = "vmask",
        VECTOR_BROADCAST = "vbroadcast",
        VECTOR_EXTRACT = "vextract",
        VECTOR_INSERT = "vinsert",
        VECTOR_ZIP = "vzip",
        VECTOR_UNZIP = "vunzip",
        VECTOR_REVERSE = "vreverse",
        VECTOR_REDUCE = "vreduce",
        VECTOR_CONVERT = "vcvt",
        VECTOR_CONVERT_INT_TO_FLOAT = "vcvt.i2f",
        VECTOR_CONVERT_FLOAT_TO_INT = "vcvt.f2i.sat",
        VECTOR_CONVERT_WIDEN = "vcvt.widen",
        VECTOR_EXTENDED_MULTIPLY = "vextmul",
        VECTOR_Q15_MULTIPLY = "vq15mulr.sat.i16",
        VECTOR_DOT2 = "vdot2.i16.s",
        VECTOR_EXTENDED_ADD_PAIR = "vextadd.pair",
        VECTOR_NARROW = "vcvt.narrow",
        VECTOR_GATHER = "vgather",
        VECTOR_DOT4 = "vdot4",
        VECTOR_POPCOUNT = "vpopcnt",
        VECTOR_ZIP_LO = "lo",
        VECTOR_ZIP_HI = "hi",
        VECTOR_128_SUFFIX = ".v128",
        I32_SUFFIX = ".i32",
        SHIFT_RIGHT_IMMEDIATE_UNSIGNED_I32 = "shri.u.i32",
        SHIFT_RIGHT_IMMEDIATE_SIGNED_I32 = "shri.s.i32",
        AND_IMMEDIATE_I32 = "andi.i32",
        OR_IMMEDIATE_I32 = "ori.i32",
        XOR_IMMEDIATE_I32 = "xori.i32",
        AND_TYPED = "and.",
        OR_TYPED = "or.",
        XOR_TYPED = "xor.",
        TRAP_CONDITION_TYPED = "trap.",
        BITCAST_GPR_TO_VECTOR_TYPED = "bitcast.g2v.",
        BITCAST_VECTOR_TO_GPR_TYPED = "bitcast.v2g.",
        VECTOR_LOAD_TYPED = "vload.",
        ATOMIC_TYPED = "atomic.",
        ATOMIC_FENCE = "fence.",
        BYTE_SWAP_TYPED = "bswap.",
        ALU_OVERFLOW_TYPED = "alu.ovf.",
        FLOAT_ADD_TYPED = "fadd.",
        FLOAT_SUBTRACT_TYPED = "fsub.",
        FLOAT_MULTIPLY_TYPED = "fmul.",
        FLOAT_DIVIDE_TYPED = "fdiv.",
        FLOAT_COPY_SIGN_TYPED = "fcopysign.",
        FLOAT_MIN_TYPED = "fmin.",
        FLOAT_MAX_TYPED = "fmax.",
        FLOAT_MULTIPLY_ADD_TYPED = "fmadd.",
        FLOAT_MULTIPLY_SUBTRACT_TYPED = "fmsub.",
        FLOAT_NEGATIVE_MULTIPLY_ADD_TYPED = "fnmadd.",
        FLOAT_NEGATIVE_MULTIPLY_SUBTRACT_TYPED = "fnmsub.",
        VECTOR_FLOAT_MULTIPLY_ADD_TYPED = "vfmadd.",
        VECTOR_FLOAT_MULTIPLY_SUBTRACT_TYPED = "vfmsub.",
        VECTOR_FLOAT_NEGATIVE_MULTIPLY_ADD_TYPED = "vfnmadd.",
        VECTOR_FLOAT_NEGATIVE_MULTIPLY_SUBTRACT_TYPED = "vfnmsub.",
        FLOAT_SQRT_TYPED = "fsqrt.",
        FLOAT_ABS_TYPED = "fabs.",
        FLOAT_NEGATE_TYPED = "fneg.",
        VECTOR_FLOAT_SQRT_TYPED = "vfsqrt.",
        VECTOR_ABS_TYPED = "vabs.",
        VECTOR_NEGATE_TYPED = "vneg.",
        FLOAT_ROUND_TYPED = "fround.",
        VECTOR_FLOAT_ROUND_TYPED = "vfround.",
        FLOAT_SET_CONDITION_TYPED = "fset.",
        FLOAT_SELECT_TYPED = "fselect.",
        CRC32C_TYPED = "crc32c.",
        VECTOR_ADD_TYPED = "vadd.",
        VECTOR_SUBTRACT_TYPED = "vsub.",
        VECTOR_MULTIPLY_TYPED = "vmul.",
        VECTOR_FLOAT_DIVIDE_TYPED = "vfdiv.",
        VECTOR_MIN_TYPED = "vmin.",
        VECTOR_MAX_TYPED = "vmax.",
        VECTOR_SELECT_TYPED = "vselect.",
        VECTOR_PERMUTE_TYPED = "vpermute.",
        VECTOR_AVERAGE_TYPED = "vavg.",
        VECTOR_SHIFT_GPR_TYPED = "vshift.gpr.",
        VECTOR_SHIFT_VECTOR_TYPED = "vshift.vr.",
        VECTOR_COMPARE_TYPED = "vcmp.",
        VECTOR_TAIL_MASK_TYPED = "vtail.mask.",
        VECTOR_BROADCAST_TYPED = "vbroadcast.",
        VECTOR_EXTRACT_TYPED = "vextract.",
        VECTOR_INSERT_TYPED = "vinsert.",
        VECTOR_REVERSE_TYPED = "vreverse.",
        VECTOR_REDUCE_TYPED = "vreduce.",
        VECTOR_CONVERT_INT_TO_FLOAT_TYPED = "vcvt.i2f.",
        VECTOR_CONVERT_FLOAT_TO_INT_TYPED = "vcvt.f2i.sat.",
        VECTOR_CONVERT_WIDEN_TYPED = "vcvt.widen.",
        VECTOR_EXTENDED_ADD_PAIR_TYPED = "vextadd.pair.",
        VECTOR_EXTENDED_MULTIPLY_TYPED = "vextmul.",
        VECTOR_NARROW_TYPED = "vcvt.narrow.",
        VECTOR_GATHER_TYPED = "vgather.",
        VECTOR_DOT4_TYPED = "vdot4.",
        VECTOR_POPCOUNT_TYPED = "vpopcnt.",
    }
}

pub(crate) mod opcode {
    pub(crate) const NOP: u8 = 0x00;
    pub(crate) const TRAP: u8 = 0x01;
    pub(crate) const JMP: u8 = 0x02;
    pub(crate) const BRANCH: u8 = 0x03;
    pub(crate) const BRANCH_ZERO: u8 = 0x04;
    pub(crate) const BRANCH_NONZERO: u8 = 0x05;
    pub(crate) const BRANCH_FLOAT: u8 = 0x06;
    pub(crate) const CALL: u8 = 0x07;
    pub(crate) const CALL_INDIRECT: u8 = 0x08;
    pub(crate) const CALL_FFI: u8 = 0x09;
    pub(crate) const RETURN: u8 = 0x0A;
    pub(crate) const SET_CONDITION: u8 = 0x0B;
    pub(crate) const SELECT: u8 = 0x0C;
    pub(crate) const BRANCH_TABLE: u8 = 0x0D;
    pub(crate) const CALL_TAIL: u8 = 0x0E;
    pub(crate) const CALL_INDIRECT_TAIL: u8 = 0x0F;
    pub(crate) const MOVE: u8 = 0x10;
    pub(crate) const ADD_IMMEDIATE: u8 = 0x11;
    pub(crate) const ADD: u8 = 0x12;
    pub(crate) const SUBTRACT: u8 = 0x13;
    pub(crate) const MULTIPLY: u8 = 0x14;
    pub(crate) const MULTIPLY_HIGH_SIGNED: u8 = 0x15;
    pub(crate) const MULTIPLY_HIGH_UNSIGNED: u8 = 0x16;
    pub(crate) const DIVIDE_SIGNED: u8 = 0x17;
    pub(crate) const DIVIDE_UNSIGNED: u8 = 0x18;
    pub(crate) const REMAINDER_SIGNED: u8 = 0x19;
    pub(crate) const REMAINDER_UNSIGNED: u8 = 0x1A;
    pub(crate) const AND: u8 = 0x1B;
    pub(crate) const OR: u8 = 0x1C;
    pub(crate) const XOR: u8 = 0x1D;
    pub(crate) const NOT: u8 = 0x1E;
    pub(crate) const SHIFT_LEFT: u8 = 0x1F;
    pub(crate) const SHIFT_RIGHT_UNSIGNED: u8 = 0x20;
    pub(crate) const SHIFT_RIGHT_SIGNED: u8 = 0x21;
    pub(crate) const SHIFT_LEFT_IMMEDIATE: u8 = 0x22;
    pub(crate) const SHIFT_RIGHT_IMMEDIATE: u8 = 0x23;
    pub(crate) const ALU_IMMEDIATE: u8 = 0x24;
    pub(crate) const BIT_COUNT: u8 = 0x25;
    pub(crate) const EXTEND: u8 = 0x26;
    pub(crate) const BITCAST: u8 = 0x27;
    pub(crate) const LOAD: u8 = 0x28;
    pub(crate) const STORE: u8 = 0x29;
    pub(crate) const LOAD_CONSTANT: u8 = 0x2A;
    pub(crate) const LEA: u8 = 0x2B;
    pub(crate) const VECTOR_LOAD: u8 = 0x2C;
    pub(crate) const VECTOR_LOAD_ALIGNED: u8 = 0x2D;
    pub(crate) const VECTOR_STORE: u8 = 0x2E;
    pub(crate) const VECTOR_STORE_ALIGNED: u8 = 0x2F;
    pub(crate) const VECTOR_LOAD_CONSTANT: u8 = 0x30;
    pub(crate) const VECTOR_LOAD_MASKED: u8 = 0x31;
    pub(crate) const VECTOR_STORE_MASKED: u8 = 0x32;
    pub(crate) const ATOMIC_LOAD: u8 = 0x33;
    pub(crate) const ATOMIC_STORE: u8 = 0x34;
    pub(crate) const ATOMIC_COMPARE_EXCHANGE: u8 = 0x35;
    pub(crate) const ATOMIC_RMW: u8 = 0x36;
    pub(crate) const ATOMIC_FENCE: u8 = 0x37;
    pub(crate) const FLOAT_ADD: u8 = 0x38;
    pub(crate) const FLOAT_SUBTRACT: u8 = 0x39;
    pub(crate) const FLOAT_MULTIPLY: u8 = 0x3A;
    pub(crate) const FLOAT_DIVIDE: u8 = 0x3B;
    pub(crate) const FLOAT_FMA: u8 = 0x3C;
    pub(crate) const FLOAT_SQRT: u8 = 0x3D;
    pub(crate) const FLOAT_ABS_NEGATE: u8 = 0x3E;
    pub(crate) const FLOAT_COPY_SIGN: u8 = 0x3F;
    pub(crate) const FLOAT_MIN: u8 = 0x40;
    pub(crate) const FLOAT_MAX: u8 = 0x41;
    pub(crate) const FLOAT_ROUND: u8 = 0x42;
    pub(crate) const FLOAT_SET_CONDITION: u8 = 0x43;
    pub(crate) const FLOAT_SELECT: u8 = 0x44;
    pub(crate) const CONVERT_INT_TO_FLOAT: u8 = 0x45;
    pub(crate) const CONVERT_FLOAT_TO_INT: u8 = 0x46;
    pub(crate) const CONVERT_FLOAT_TO_FLOAT: u8 = 0x47;
    pub(crate) const PREFETCH: u8 = 0x48;
    pub(crate) const BYTE_SWAP: u8 = 0x49;
    pub(crate) const ROTATE_LEFT: u8 = 0x4A;
    pub(crate) const ROTATE_RIGHT: u8 = 0x4B;
    pub(crate) const VECTOR_MOVE: u8 = 0x4C;
    pub(crate) const VECTOR_ADD: u8 = 0x4D;
    pub(crate) const VECTOR_SUBTRACT: u8 = 0x4E;
    pub(crate) const VECTOR_MULTIPLY: u8 = 0x4F;
    pub(crate) const VECTOR_DIVIDE: u8 = 0x50;
    pub(crate) const VECTOR_FMA: u8 = 0x51;
    pub(crate) const VECTOR_SQRT: u8 = 0x52;
    pub(crate) const VECTOR_ABS_NEGATE: u8 = 0x53;
    pub(crate) const VECTOR_BITWISE: u8 = 0x54;
    pub(crate) const VECTOR_MIN: u8 = 0x55;
    pub(crate) const VECTOR_MAX: u8 = 0x56;
    pub(crate) const VECTOR_ROUND: u8 = 0x57;
    pub(crate) const VECTOR_SHIFT_GPR: u8 = 0x58;
    pub(crate) const VECTOR_SHIFT_VECTOR: u8 = 0x59;
    pub(crate) const VECTOR_COMPARE: u8 = 0x5A;
    pub(crate) const VECTOR_TAIL_MASK: u8 = 0x5B;
    pub(crate) const VECTOR_MASK_OPERATION: u8 = 0x5C;
    pub(crate) const VECTOR_MASK_TEST: u8 = 0x5D;
    pub(crate) const VECTOR_SELECT: u8 = 0x5E;
    pub(crate) const VECTOR_BROADCAST: u8 = 0x5F;
    pub(crate) const VECTOR_EXTRACT: u8 = 0x60;
    pub(crate) const VECTOR_INSERT: u8 = 0x61;
    pub(crate) const VECTOR_ZIP: u8 = 0x62;
    pub(crate) const VECTOR_UNZIP: u8 = 0x63;
    pub(crate) const VECTOR_REVERSE: u8 = 0x64;
    pub(crate) const VECTOR_PERMUTE: u8 = 0x65;
    pub(crate) const VECTOR_SHUFFLE: u8 = 0x66;
    pub(crate) const VECTOR_REDUCE: u8 = 0x67;
    pub(crate) const VECTOR_CONVERT_INT_TO_FLOAT: u8 = 0x68;
    pub(crate) const VECTOR_CONVERT_FLOAT_TO_INT: u8 = 0x69;
    pub(crate) const VECTOR_WIDEN: u8 = 0x6A;
    pub(crate) const VECTOR_NARROW: u8 = 0x6B;
    pub(crate) const VECTOR_AVERAGE: u8 = 0x6C;
    pub(crate) const VECTOR_GATHER: u8 = 0x6D;
    pub(crate) const VECTOR_DOT4: u8 = 0x6E;
    pub(crate) const VECTOR_POPCOUNT: u8 = 0x6F;
    pub(crate) const LOAD_INDEXED: u8 = 0x70;
    pub(crate) const STORE_INDEXED: u8 = 0x71;
    pub(crate) const LEA_GLOBAL: u8 = 0x72;
    pub(crate) const LEA_FUNCTION: u8 = 0x73;
    pub(crate) const TLS_ADDRESS: u8 = 0x74;
    pub(crate) const ALU_OVERFLOW: u8 = 0x75;
    pub(crate) const TRAP_CONDITIONAL: u8 = 0x76;
    pub(crate) const EXCEPTION_THROW: u8 = 0x77;
    pub(crate) const EXCEPTION_THROW_REFERENCE: u8 = 0x78;
    pub(crate) const EXCEPTION_DROP: u8 = 0x79;
    pub(crate) const PAUSE: u8 = 0x7A;
    pub(crate) const PEXT: u8 = 0x7B;
    pub(crate) const PDEP: u8 = 0x7C;
    pub(crate) const CRC32C: u8 = 0x7D;
    pub(crate) const VECTOR_EXTENDED_MULTIPLY: u8 = 0x80;
    pub(crate) const VECTOR_EXTENDED_MULTIPLY_V128: u8 = 0x81;
    pub(crate) const VECTOR_Q15_MULTIPLY: u8 = 0x82;
    pub(crate) const VECTOR_Q15_MULTIPLY_V128: u8 = 0x83;
    pub(crate) const VECTOR_DOT2: u8 = 0x84;
    pub(crate) const VECTOR_DOT2_V128: u8 = 0x85;
    pub(crate) const VECTOR_EXTENDED_ADD_PAIR: u8 = 0x86;
    pub(crate) const VECTOR_EXTENDED_ADD_PAIR_V128: u8 = 0x87;
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Instruction {
    word: u32,
    pub(crate) opcode: u8,
    pub(crate) vector_bytes: usize,
}

impl Instruction {
    pub(crate) fn decode(word: u32) -> Self {
        let raw_opcode = (word >> 24) as u8;
        let (opcode, vector_bytes) = decode_vector_opcode(raw_opcode).unwrap_or((raw_opcode, 32));
        Self {
            word,
            opcode,
            vector_bytes,
        }
    }

    pub(crate) fn canonical_word(self) -> u32 {
        (self.word & 0x00FF_FFFF) | (u32::from(self.opcode) << 24)
    }

    pub(crate) fn rd(self) -> usize {
        ((self.word >> 20) & 0xF) as usize
    }

    pub(crate) fn ra(self) -> usize {
        ((self.word >> 16) & 0xF) as usize
    }

    pub(crate) fn rb(self) -> usize {
        ((self.word >> 12) & 0xF) as usize
    }

    pub(crate) fn type4(self) -> u8 {
        ((self.word >> 8) & 0xF) as u8
    }

    pub(crate) fn flags(self) -> u8 {
        self.word as u8
    }
}

pub(crate) fn decode_vector_opcode(opcode: u8) -> Option<(u8, usize)> {
    use self::opcode::*;

    if opcode == VECTOR_EXTENDED_MULTIPLY {
        return Some((VECTOR_EXTENDED_MULTIPLY, 32));
    }
    if opcode == VECTOR_EXTENDED_MULTIPLY_V128 {
        return Some((VECTOR_EXTENDED_MULTIPLY, 16));
    }
    if matches!(
        opcode,
        VECTOR_Q15_MULTIPLY | VECTOR_DOT2 | VECTOR_EXTENDED_ADD_PAIR
    ) {
        return Some((opcode, 32));
    }
    if opcode == VECTOR_Q15_MULTIPLY_V128 {
        return Some((VECTOR_Q15_MULTIPLY, 16));
    }
    if opcode == VECTOR_DOT2_V128 {
        return Some((VECTOR_DOT2, 16));
    }
    if opcode == VECTOR_EXTENDED_ADD_PAIR_V128 {
        return Some((VECTOR_EXTENDED_ADD_PAIR, 16));
    }
    let base_opcode = if matches!(opcode, 0xAC..=0xB2 | 0xCC..=0xEF) {
        opcode & 0x7F
    } else {
        opcode
    };
    if matches!(base_opcode, VECTOR_LOAD..=VECTOR_STORE_MASKED | VECTOR_MOVE..=VECTOR_POPCOUNT) {
        Some((base_opcode, if opcode == base_opcode { 32 } else { 16 }))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_vector_aliases_without_changing_operand_bits() {
        for (opcode, base, bytes) in [
            (0x2c, 0x2c, 32),
            (0xac, 0x2c, 16),
            (0xef, 0x6f, 16),
            (0x80, 0x80, 32),
            (0x81, 0x80, 16),
            (0x83, 0x82, 16),
            (0x85, 0x84, 16),
            (0x87, 0x86, 16),
            (0xfe, 0xfe, 32),
        ] {
            let instruction = Instruction::decode((opcode << 24) | 0x00ab_cdef);
            assert_eq!(instruction.opcode, base as u8);
            assert_eq!(instruction.vector_bytes, bytes);
            assert_eq!(instruction.canonical_word(), (base << 24) | 0x00ab_cdef);
            assert_eq!(
                (instruction.rd(), instruction.ra(), instruction.rb()),
                (10, 11, 12)
            );
            assert_eq!((instruction.type4(), instruction.flags()), (13, 0xef));
        }
    }
}
