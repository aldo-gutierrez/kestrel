use std::error::Error;
use std::fs;
use std::hint::black_box;
use std::time::{Duration, Instant};

use kestrel::{Module, assemble};

const INTERPRETER_ITERATIONS: u64 = 100_000;
const AOT_ITERATIONS: u64 = 1_000_000;
const SAMPLES: usize = 5;

fn q15_source(direct: bool, iterations: u64) -> String {
    let operation = if direct {
        "  vq15mulr.sat.i16.v128 vr0, vr1, vr2\n"
    } else {
        "  vcvt.widen.lo.i16.v128 vr3, vr1\n\
             \x20 vcvt.widen.lo.i16.v128 vr4, vr2\n\
             \x20 vmul.i32.v128 vr5, vr3, vr4\n\
             \x20 vcvt.widen.hi.i16.v128 vr6, vr1\n\
             \x20 vcvt.widen.hi.i16.v128 vr7, vr2\n\
             \x20 vmul.i32.v128 vr8, vr6, vr7\n\
             \x20 vadd.i32.v128 vr10, vr5, vr9\n\
             \x20 vadd.i32.v128 vr11, vr8, vr9\n\
             \x20 vshift.gpr.sra.i32.v128 vr12, vr10, r12\n\
             \x20 vshift.gpr.sra.i32.v128 vr13, vr11, r12\n\
             \x20 vcvt.narrow.sat.i32.v128 vr0, vr12, vr13\n"
    };
    let setup = if direct {
        String::new()
    } else {
        "  addi r10, r0, 1\n\
         \x20 shli r10, r10, 14\n\
         \x20 vbroadcast.i32.v128 vr9, r10\n\
         \x20 addi r12, r0, 15\n"
            .to_owned()
    };
    format!(
        ".sig main_sig () -> (u64)\n\
.entry main\n\
.rodata\n\
.align 16\n\
input_a:\n\
  .i16 32767, -32768, 16384, -16384, 0, 1000, -1000, 1\n\
input_b:\n\
  .i16 32767, -32768, 16384, 16384, -32768, 1000, 1000, 16384\n\
iterations:\n\
  .u64 {iterations}\n\
.end\n\
.func main main_sig\n\
  vload.const.v128 vr1, input_a\n\
  vload.const.v128 vr2, input_b\n\
  ld.const r13, iterations\n\
{setup}\
loop:\n\
{operation}\
  vmov.v128 vr1, vr0\n\
  addi r13, r13, -1\n\
  br.nz r13, loop\n\
  vreduce.add.i16.v128 vr4, vr0\n\
  vextract.i16.v128 r0, vr4[0]\n\
  ret\n\
.end\n"
    )
}

fn dot_source(direct: bool, iterations: u64) -> String {
    let operation = if direct {
        "  vdot2.i16.s.v128 vr0, vr1, vr2\n"
    } else {
        "  vextmul.lo.i16.v128 vr5, vr1, vr2\n\
             \x20 vextmul.hi.i16.v128 vr8, vr1, vr2\n\
             \x20 vpermute.i32.v128 vr12, vr5, vr9\n\
             \x20 vadd.i32.v128 vr13, vr5, vr12\n\
             \x20 vpermute.i32.v128 vr12, vr8, vr9\n\
             \x20 vadd.i32.v128 vr5, vr8, vr12\n\
             \x20 vpermute.i32.v128 vr12, vr13, vr10\n\
             \x20 vpermute.i32.v128 vr13, vr5, vr10\n\
             \x20 vzip.lo.i32.v128 vr0, vr12, vr13\n\
             \x20 vpermute.i32.v128 vr0, vr0, vr11\n"
    };
    let setup = if direct {
        String::new()
    } else {
        "  vload.const.v128 vr9, swap_pairs\n\
         \x20 vload.const.v128 vr10, compact_pairs\n\
         \x20 vload.const.v128 vr11, order_results\n"
            .to_owned()
    };
    let shuffle_data = if direct {
        String::new()
    } else {
        ".align 16\n\
swap_pairs:\n\
  .u32 1, 0, 3, 2\n\
compact_pairs:\n\
  .u32 0, 2, 0, 2\n\
order_results:\n\
  .u32 0, 2, 1, 3\n"
            .to_owned()
    };
    format!(
        ".sig main_sig () -> (u64)\n\
.entry main\n\
.rodata\n\
.align 16\n\
input_a:\n\
  .i16 -32768, -32768, 32767, 32767, 1234, -2345, 7, 9\n\
input_b:\n\
  .i16 -32768, -32768, 32767, 32767, -2, 3, -8, 11\n\
iterations:\n\
  .u64 {iterations}\n\
{shuffle_data}\
.end\n\
.func main main_sig\n\
  vload.const.v128 vr1, input_a\n\
  vload.const.v128 vr2, input_b\n\
  ld.const r13, iterations\n\
{setup}\
loop:\n\
{operation}\
  vcvt.narrow.wrap.i16.v128 vr1, vr0, vr0\n\
  addi r13, r13, -1\n\
  br.nz r13, loop\n\
  vreduce.add.i32.v128 vr4, vr0\n\
  vextract.i32.v128 r0, vr4[0]\n\
  ret\n\
.end\n"
    )
}

fn median_run_time(module: &mut Module) -> Result<Duration, Box<dyn Error>> {
    black_box(module.run()?.r0);
    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let start = Instant::now();
        black_box(module.run()?.r0);
        samples.push(start.elapsed());
    }
    samples.sort_unstable();
    Ok(samples[SAMPLES / 2])
}

fn measure_pair(
    label: &str,
    interpreter_baseline: String,
    interpreter_direct: String,
    aot_baseline: String,
    aot_direct: String,
    output_dir: &str,
) -> Result<(), Box<dyn Error>> {
    let baseline_bytes = assemble(&interpreter_baseline)?;
    let direct_bytes = assemble(&interpreter_direct)?;
    let mut baseline = Module::parse(&baseline_bytes)?;
    let mut direct = Module::parse(&direct_bytes)?;
    let baseline_result = baseline.run()?.r0;
    let direct_result = direct.run()?.r0;
    if baseline_result != direct_result {
        return Err(format!("{label} baseline and opcode results differ").into());
    }
    let baseline_time = median_run_time(&mut baseline)?;
    let direct_time = median_run_time(&mut direct)?;
    let baseline_aot_bytes = assemble(&aot_baseline)?;
    let direct_aot_bytes = assemble(&aot_direct)?;
    fs::write(
        format!("{output_dir}/{label}_sequence.c"),
        kestrel::aot::generate_c(&Module::parse(&baseline_aot_bytes)?)?,
    )?;
    fs::write(
        format!("{output_dir}/{label}_opcode.c"),
        kestrel::aot::generate_c(&Module::parse(&direct_aot_bytes)?)?,
    )?;

    println!(
        "{label}: interpreter {baseline_time:?} -> {direct_time:?} ({:.2}x)",
        baseline_time.as_secs_f64() / direct_time.as_secs_f64()
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let output_dir = "target/qmath-benchmark";
    fs::create_dir_all(output_dir)?;
    println!(
        "interpreter iterations: {INTERPRETER_ITERATIONS}; AOT iterations: {AOT_ITERATIONS}; median of {SAMPLES}"
    );
    measure_pair(
        "q15",
        q15_source(false, INTERPRETER_ITERATIONS),
        q15_source(true, INTERPRETER_ITERATIONS),
        q15_source(false, AOT_ITERATIONS),
        q15_source(true, AOT_ITERATIONS),
        output_dir,
    )?;
    measure_pair(
        "dot_i16",
        dot_source(false, INTERPRETER_ITERATIONS),
        dot_source(true, INTERPRETER_ITERATIONS),
        dot_source(false, AOT_ITERATIONS),
        dot_source(true, AOT_ITERATIONS),
        output_dir,
    )?;
    println!(
        "AOT C files emitted under {output_dir}; compile each sequence/opcode pair with identical AVX2 flags."
    );
    Ok(())
}
