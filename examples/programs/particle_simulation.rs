const PARTICLE_COUNT: usize = 9;
const DIMENSIONS: usize = 3;
const STEP_COUNT: usize = 10;

#[derive(Clone)]
struct SimulationResult {
    positions: [[f64; DIMENSIONS]; PARTICLE_COUNT],
    velocities: [[f64; DIMENSIONS]; PARTICLE_COUNT],
    energy: f64,
}

fn initialize() -> (
    [[f64; DIMENSIONS]; PARTICLE_COUNT],
    [[f64; DIMENSIONS]; PARTICLE_COUNT],
    [f64; PARTICLE_COUNT],
) {
    let mut positions = [[0.0; DIMENSIONS]; PARTICLE_COUNT];
    let mut velocities = [[0.0; DIMENSIONS]; PARTICLE_COUNT];
    let mut masses = [0.0; PARTICLE_COUNT];
    for i in 0..PARTICLE_COUNT {
        masses[i] = 1.0 + i as f64 / 8.0;
        for d in 0..DIMENSIONS {
            positions[i][d] = (((7 * i + 11 * d) % 17) as i32 - 8) as f64 / 8.0;
            velocities[i][d] = (((5 * i + 3 * d) % 13) as i32 - 6) as f64 / 64.0;
        }
    }
    (positions, velocities, masses)
}

fn simulate(steps: usize, edge_case: bool) -> SimulationResult {
    let dt: f64 = 1.0 / 64.0;
    let epsilon: f64 = 1.0 / 16.0;
    let (mut positions, mut velocities, masses) = initialize();
    if edge_case {
        positions[1] = positions[0];
        velocities[0] = [0.0; DIMENSIONS];
        velocities[1] = [0.0; DIMENSIONS];
    }

    for _ in 0..steps {
        let mut acceleration = [[0.0; DIMENSIONS]; PARTICLE_COUNT];
        for i in 0..PARTICLE_COUNT {
            for j in 0..PARTICLE_COUNT {
                if i == j {
                    continue;
                }
                let mut delta = [0.0; DIMENSIONS];
                let mut r2 = 0.0;
                for d in 0..DIMENSIONS {
                    delta[d] = positions[j][d] - positions[i][d];
                    r2 += delta[d] * delta[d];
                }
                r2 += epsilon;
                let scale = masses[j] / (r2 * r2.sqrt());
                for d in 0..DIMENSIONS {
                    acceleration[i][d] = delta[d].mul_add(scale, acceleration[i][d]);
                }
            }
        }

        for i in 0..PARTICLE_COUNT {
            for d in 0..DIMENSIONS {
                let velocity = dt
                    .mul_add(acceleration[i][d], velocities[i][d])
                    .max(-2.0)
                    .min(2.0);
                velocities[i][d] = velocity;
                positions[i][d] = dt.mul_add(velocity, positions[i][d]);
            }
        }
    }

    let mut energy = 0.0;
    for i in 0..PARTICLE_COUNT {
        let mut speed_squared = velocities[i][0] * velocities[i][0];
        speed_squared += velocities[i][1] * velocities[i][1];
        speed_squared += velocities[i][2] * velocities[i][2];
        energy += 0.5 * masses[i] * speed_squared;
    }
    SimulationResult {
        positions,
        velocities,
        energy,
    }
}

fn hash_byte(hash: &mut u64, byte: u8) {
    *hash ^= u64::from(byte);
    *hash = hash.wrapping_mul(1_099_511_628_211);
}

fn fingerprint(result: &SimulationResult) -> u64 {
    let mut hash = 14_695_981_039_346_656_037u64;
    for particle in result.positions {
        for value in particle {
            for byte in ((value * 1.0e10).round_ties_even() as i64).to_le_bytes() {
                hash_byte(&mut hash, byte);
            }
        }
    }
    for particle in result.velocities {
        for value in particle {
            for byte in ((value * 1.0e10).round_ties_even() as i64).to_le_bytes() {
                hash_byte(&mut hash, byte);
            }
        }
    }
    for byte in ((result.energy * 1.0e10).round_ties_even() as i64).to_le_bytes() {
        hash_byte(&mut hash, byte);
    }
    hash
}

fn is_finite(result: &SimulationResult) -> bool {
    result
        .positions
        .iter()
        .flatten()
        .chain(result.velocities.iter().flatten())
        .all(|value| value.is_finite())
        && result.energy.is_finite()
}

fn main() {
    let result = simulate(STEP_COUNT, false);
    let edge_case = simulate(1, true);
    if !is_finite(&edge_case) {
        eprintln!("particle edge-case validation failed");
        std::process::exit(1);
    }

    print!("positions=");
    for (i, value) in result.positions.iter().flatten().enumerate() {
        if i != 0 {
            print!(",");
        }
        print!("{value:.17e}");
    }
    println!();
    print!("velocities=");
    for (i, value) in result.velocities.iter().flatten().enumerate() {
        if i != 0 {
            print!(",");
        }
        print!("{value:.17e}");
    }
    println!();
    println!("energy={:.17e}", result.energy);
    println!("result={:016x}", fingerprint(&result));
}
