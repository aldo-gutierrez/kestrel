use std::error::Error;
use std::fs;
use std::hint::black_box;
use std::time::{Duration, Instant};

use kestrel::{Module, assemble};

const ITERATIONS: u64 = 200_000;
const AOT_ITERATIONS: u64 = 5_000_000;
const SAMPLES: usize = 7;

fn benchmark_source(extended: bool, iterations: u64) -> String {
    let multiply = if extended {
        "  vextmul.lo.i16 vr5, vr1, vr2\n"
    } else {
        "  vcvt.widen.lo.i16 vr3, vr1\n\
         \x20 vcvt.widen.lo.i16 vr4, vr2\n\
         \x20 vmul.i32 vr5, vr3, vr4\n"
    };

    format!(
        ".sig main_sig () -> (u64)\n\
.entry main\n\
.rodata\n\
.align 32\n\
input_a:\n\
  .i16 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16\n\
input_b:\n\
  .i16 3, 5, 7, 9, 11, 13, 15, 17, 19, 21, 23, 25, 27, 29, 31, 33\n\
iterations:\n\
  .u64 {iterations}\n\
.end\n\
.func main main_sig\n\
  vload.const vr1, input_a\n\
  vload.const vr2, input_b\n\
  ld.const r13, iterations\n\
loop:\n\
{multiply}\
  vcvt.narrow.wrap.i16 vr1, vr5, vr5\n\
  addi r13, r13, -1\n\
  br.nz r13, loop\n\
  vreduce.add.i32 vr6, vr5\n\
  vextract.i32 r0, vr6[0]\n\
  ret\n\
.end\n"
    )
}

fn sample_times(module: &mut Module) -> Result<Vec<Duration>, Box<dyn Error>> {
    black_box(module.run()?.r0);
    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let start = Instant::now();
        black_box(module.run()?.r0);
        samples.push(start.elapsed());
    }
    samples.sort_unstable();
    Ok(samples)
}

fn main() -> Result<(), Box<dyn Error>> {
    let baseline_source = benchmark_source(false, ITERATIONS);
    let extended_source = benchmark_source(true, ITERATIONS);
    let baseline_bytes = assemble(&baseline_source)?;
    let extended_bytes = assemble(&extended_source)?;
    let mut baseline = Module::parse(&baseline_bytes)?;
    let mut extended = Module::parse(&extended_bytes)?;
    let baseline_result = baseline.run()?.r0;
    let extended_result = extended.run()?.r0;
    if baseline_result != extended_result {
        return Err("widen-plus-multiply and vextmul results differ".into());
    }

    let baseline_median = sample_times(&mut baseline)?[SAMPLES / 2];
    let extended_median = sample_times(&mut extended)?[SAMPLES / 2];

    let output_dir = "target/extmul-benchmark";
    fs::create_dir_all(output_dir)?;
    let baseline_aot = Module::parse(&assemble(&benchmark_source(false, AOT_ITERATIONS))?)?;
    let extended_aot = Module::parse(&assemble(&benchmark_source(true, AOT_ITERATIONS))?)?;
    fs::write(
        format!("{output_dir}/sequence.c"),
        kestrel::aot::generate_c(&baseline_aot)?,
    )?;
    fs::write(
        format!("{output_dir}/extended.c"),
        kestrel::aot::generate_c(&extended_aot)?,
    )?;

    println!("interpreter iterations per sample: {ITERATIONS}");
    println!("matching result: 0x{baseline_result:016X}");
    println!("samples: {SAMPLES} (median)");
    println!("widen + multiply: {baseline_median:?}");
    println!("vextmul:           {extended_median:?}");
    println!(
        "interpreter speedup: {:.2}x",
        baseline_median.as_secs_f64() / extended_median.as_secs_f64()
    );
    println!("AOT iterations per run: {AOT_ITERATIONS}");
    println!(
        "AOT C emitted under {output_dir}; compile both with the same AVX2 flags to compare native speed."
    );
    Ok(())
}
