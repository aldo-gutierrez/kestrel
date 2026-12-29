const WIDTH: usize = 19;
const HEIGHT: usize = 13;
const PIXELS: usize = WIDTH * HEIGHT;
const PAD_WIDTH: usize = WIDTH + 2;
const PAD_HEIGHT: usize = HEIGHT + 2;

fn fnv1a64_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    hash
}

fn main() {
    let mut rgb = vec![0u8; PIXELS * 3];
    let mut grayscale = vec![0u8; PIXELS];
    let mut padded = vec![0u8; PAD_WIDTH * PAD_HEIGHT];
    let mut blurred = vec![0u8; PIXELS];
    let mut gamma = [0u8; 256];
    let mut output = vec![0u8; PIXELS];
    let mut histogram = [0u64; 16];
    let mut lit_count = 0u64;

    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let pixel = y * WIDTH + x;
            rgb[3 * pixel] = (17 * x + 13 * y + 29) as u8;
            rgb[3 * pixel + 1] = (7 * x + 23 * y + 71) as u8;
            rgb[3 * pixel + 2] = (31 * x + 5 * y + 11) as u8;
            let red = u32::from(rgb[3 * pixel]);
            let green = u32::from(rgb[3 * pixel + 1]);
            let blue = u32::from(rgb[3 * pixel + 2]);
            grayscale[pixel] = ((77 * red + 150 * green + 29 * blue + 128) >> 8) as u8;
        }
    }

    for y in 0..PAD_HEIGHT {
        let source_y = if y == 0 {
            0
        } else if y == PAD_HEIGHT - 1 {
            HEIGHT - 1
        } else {
            y - 1
        };
        for x in 0..PAD_WIDTH {
            let source_x = if x == 0 {
                0
            } else if x == PAD_WIDTH - 1 {
                WIDTH - 1
            } else {
                x - 1
            };
            padded[y * PAD_WIDTH + x] = grayscale[source_y * WIDTH + source_x];
        }
    }

    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let center = (y + 1) * PAD_WIDTH + x + 1;
            let mut sum = 0u32;
            for dy in 0..3 {
                for dx in 0..3 {
                    sum += u32::from(padded[center + dy * PAD_WIDTH + dx - PAD_WIDTH - 1]);
                }
            }
            blurred[y * WIDTH + x] = ((sum + 4) / 9) as u8;
        }
    }

    for i in 0..256 {
        gamma[i] = ((i * i + 127) / 255) as u8;
    }
    for i in 0..PIXELS {
        let value = gamma[usize::from(blurred[i])];
        output[i] = value;
        histogram[usize::from(value >> 4)] += 1;
        lit_count += u64::from(value >= 128);
    }
    let packed_output = output.clone();

    let output_hash = fnv1a64_update(14_695_981_039_346_656_037, &packed_output);
    let histogram_bytes = histogram
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect::<Vec<_>>();
    let result_hash = fnv1a64_update(
        fnv1a64_update(output_hash, &histogram_bytes),
        &lit_count.to_le_bytes(),
    );

    print!("output_hex=");
    for byte in &packed_output {
        print!("{byte:02x}");
    }
    println!();
    print!("histogram=");
    for (i, count) in histogram.iter().enumerate() {
        if i != 0 {
            print!(",");
        }
        print!("{count}");
    }
    println!();
    println!("lit_count={lit_count}");
    println!("output_fnv64={output_hash:016x}");
    println!("result={result_hash:016x}");
}
