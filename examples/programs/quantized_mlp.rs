const INPUT_COUNT: usize = 70;
const HIDDEN_COUNT: usize = 16;
const OUTPUT_COUNT: usize = 10;
const INPUT_PADDED: usize = 96;
const HIDDEN_PADDED: usize = 32;

fn signed_value(value: usize) -> i8 {
    ((value % 255) as i32 - 127) as i8
}

fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let mantissa = bits & 0x7f_ffff;
    let mut exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;

    if exponent <= 0 {
        if exponent < -10 {
            return sign;
        }
        let significand = mantissa | 0x80_0000;
        let shift = (14 - exponent) as u32;
        let mut rounded = significand >> shift;
        let remainder = significand & ((1u32 << shift) - 1);
        let halfway = 1u32 << (shift - 1);
        if remainder > halfway || (remainder == halfway && rounded & 1 != 0) {
            rounded += 1;
        }
        return sign | rounded as u16;
    }
    if exponent >= 31 {
        return sign | 0x7c00;
    }

    let mut rounded = mantissa >> 13;
    let remainder = mantissa & 0x1fff;
    if remainder > 0x1000 || (remainder == 0x1000 && rounded & 1 != 0) {
        rounded += 1;
        if rounded == 0x400 {
            rounded = 0;
            exponent += 1;
            if exponent >= 31 {
                return sign | 0x7c00;
            }
        }
    }
    sign | ((exponent as u16) << 10) | rounded as u16
}

fn hash_byte(hash: &mut u64, byte: u8) {
    *hash ^= u64::from(byte);
    *hash = hash.wrapping_mul(1_099_511_628_211);
}

fn hash_u32_le(hash: &mut u64, value: u32) {
    for shift in (0..32).step_by(8) {
        hash_byte(hash, (value >> shift) as u8);
    }
}

fn hash_u16_le(hash: &mut u64, value: u16) {
    hash_byte(hash, value as u8);
    hash_byte(hash, (value >> 8) as u8);
}

fn main() {
    let mut input = [0i8; INPUT_COUNT];
    let mut weights1 = [[0i8; INPUT_PADDED]; HIDDEN_COUNT];
    let mut bias1 = [0i32; HIDDEN_COUNT];
    let mut hidden = [0i8; HIDDEN_COUNT];
    let mut weights2 = [[0i8; HIDDEN_PADDED]; OUTPUT_COUNT];
    let mut bias2 = [0i32; OUTPUT_COUNT];
    let mut accumulators = [0i32; OUTPUT_COUNT];
    let mut scores = [0u16; OUTPUT_COUNT];

    for i in 0..INPUT_COUNT {
        input[i] = signed_value(37 * i + 11);
    }
    for j in 0..HIDDEN_COUNT {
        bias1[j] = ((19 * j + 5) % 31) as i32 - 15;
        for i in 0..INPUT_COUNT {
            weights1[j][i] = signed_value(17 * i + 29 * j + 3);
        }
    }
    for j in 0..OUTPUT_COUNT {
        bias2[j] = ((19 * j + 5) % 31) as i32 - 15;
        for i in 0..HIDDEN_COUNT {
            weights2[j][i] = signed_value(13 * i + 31 * j + 7);
        }
    }

    for j in 0..HIDDEN_COUNT {
        let mut sum = bias1[j];
        for i in 0..INPUT_COUNT {
            sum += i32::from(input[i]) * i32::from(weights1[j][i]);
        }
        hidden[j] = (sum >> 7).clamp(0, 127) as i8;
    }

    for j in 0..OUTPUT_COUNT {
        let mut sum = bias2[j];
        for i in 0..HIDDEN_COUNT {
            sum += i32::from(hidden[i]) * i32::from(weights2[j][i]);
        }
        accumulators[j] = sum;
        scores[j] = f32_to_f16(sum as f32 * 0.125);
    }

    let predicted = (1..OUTPUT_COUNT).fold(0, |best, i| {
        if accumulators[i] > accumulators[best] {
            i
        } else {
            best
        }
    });
    let mut accumulator_hash = 14_695_981_039_346_656_037u64;
    let mut result_hash = accumulator_hash;
    for accumulator in accumulators {
        hash_u32_le(&mut accumulator_hash, accumulator as u32);
        hash_u32_le(&mut result_hash, accumulator as u32);
    }
    for score in scores {
        hash_u16_le(&mut result_hash, score);
    }
    hash_u32_le(&mut result_hash, predicted as u32);

    print!("accumulators=");
    for (i, value) in accumulators.iter().enumerate() {
        if i != 0 {
            print!(",");
        }
        print!("{value}");
    }
    println!();
    print!("scores_f16=");
    for (i, value) in scores.iter().enumerate() {
        if i != 0 {
            print!(",");
        }
        print!("{value:04x}");
    }
    println!();
    println!("predicted_class={predicted}");
    println!("accumulator_fnv64={accumulator_hash:016x}");
    println!("result={result_hash:016x}");
}
