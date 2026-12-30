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
    if opcode == 0x80 {
        return Some((0x80, 32));
    }
    if opcode == 0x81 {
        return Some((0x80, 16));
    }
    if matches!(opcode, 0x82 | 0x84 | 0x86) {
        return Some((opcode, 32));
    }
    if opcode == 0x83 {
        return Some((0x82, 16));
    }
    if opcode == 0x85 {
        return Some((0x84, 16));
    }
    if opcode == 0x87 {
        return Some((0x86, 16));
    }
    let base_opcode = if matches!(opcode, 0xAC..=0xB2 | 0xCC..=0xEF) {
        opcode & 0x7F
    } else {
        opcode
    };
    if matches!(base_opcode, 0x2C..=0x32 | 0x4C..=0x6F) {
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
