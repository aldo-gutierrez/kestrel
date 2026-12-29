const BLOCK_COUNT: usize = 16;
const LITERAL_SIZE: usize = 96;
const INPUT_CAPACITY: usize =
    BLOCK_COUNT * LITERAL_SIZE + BLOCK_COUNT * 3 + BLOCK_COUNT * (BLOCK_COUNT - 1) / 2 + 130;
const ENCODED_CAPACITY: usize = INPUT_CAPACITY + 32;

fn generate_input() -> Vec<u8> {
    let mut input = Vec::with_capacity(INPUT_CAPACITY);

    for block in 0..BLOCK_COUNT {
        for i in 0..LITERAL_SIZE {
            input.push((31 * block + 73 * i + 19) as u8);
        }
        input.extend(std::iter::repeat_n((17 * block) as u8, 3 + block));
    }

    input.extend(std::iter::repeat_n(0xA5, 130));
    input
}

fn count_run(input: &[u8], start: usize) -> usize {
    let mut count = 1;
    while count < 130 && start + count < input.len() && input[start + count] == input[start] {
        count += 1;
    }
    count
}

fn encode(input: &[u8]) -> Vec<u8> {
    let mut encoded = Vec::with_capacity(ENCODED_CAPACITY);
    let mut index = 0;

    while index < input.len() {
        let run = count_run(input, index);
        if run >= 3 {
            encoded.push(0x80 | (run - 3) as u8);
            encoded.push(input[index]);
            index += run;
            continue;
        }

        let start = index;
        let mut literal_length = 0;
        while index < input.len() && literal_length < 128 {
            if literal_length != 0 && count_run(input, index) >= 3 {
                break;
            }
            index += 1;
            literal_length += 1;
        }

        encoded.push((literal_length - 1) as u8);
        encoded.extend_from_slice(&input[start..start + literal_length]);
    }

    encoded
}

fn decode(encoded: &[u8], output_capacity: usize) -> Result<Vec<u8>, &'static str> {
    let mut output = Vec::with_capacity(output_capacity);
    let mut index = 0;

    while index < encoded.len() {
        let control = encoded[index];
        index += 1;
        if control & 0x80 == 0 {
            let count = control as usize + 1;
            if count > encoded.len() - index || count > output_capacity - output.len() {
                return Err("invalid literal packet");
            }
            output.extend_from_slice(&encoded[index..index + count]);
            index += count;
        } else {
            let count = (control as usize & 0x7F) + 3;
            if index == encoded.len() || count > output_capacity - output.len() {
                return Err("invalid run packet");
            }
            output.extend(std::iter::repeat_n(encoded[index], count));
            index += 1;
        }
    }

    Ok(output)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 14_695_981_039_346_656_037u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    hash
}

fn rejects_malformed_packets() -> bool {
    decode(&[0x00], 1).is_err() && decode(&[0x80], 1).is_err() && decode(&[0x00, 0x55], 0).is_err()
}

fn main() -> Result<(), &'static str> {
    let input = generate_input();
    if input.len() != INPUT_CAPACITY || !rejects_malformed_packets() {
        return Err("RLE workload failed validation");
    }

    let encoded = encode(&input);
    let decoded = decode(&encoded, INPUT_CAPACITY)?;
    if decoded != input {
        return Err("RLE roundtrip mismatch");
    }

    let input_hash = fnv1a64(&input);
    let encoded_hash = fnv1a64(&encoded);
    let decoded_hash = fnv1a64(&decoded);
    let result = input_hash
        ^ encoded_hash.rotate_left(17)
        ^ decoded_hash.rotate_left(37)
        ^ encoded.len() as u64;

    println!("input_len={}", input.len());
    println!("encoded_len={}", encoded.len());
    println!("input_fnv64={input_hash:016x}");
    println!("encoded_fnv64={encoded_hash:016x}");
    println!("decoded_fnv64={decoded_hash:016x}");
    println!("roundtrip=true");
    println!("result={result:016x}");
    print!("encoded_hex=");
    for byte in &encoded {
        print!("{byte:02x}");
    }
    println!();
    Ok(())
}
