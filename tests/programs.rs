use std::sync::{Arc, Mutex};
use std::thread;

use kestrel::{GuestRegisters, HostRegistry, Module};

extern "C" fn host_transform(worker_id: u64, job_index: u64) -> u64 {
    (worker_id << 32) | job_index
}

#[test]
fn rle_kbcasm_matches_reference_fingerprint() {
    let source = include_str!("../examples/programs/rle_codec.kbcasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 0xE89F_51CD_734C_9025);
}

#[test]
fn host_integration_matches_reference_fingerprint() {
    let source = include_str!("../examples/programs/host_integration.kbcasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 0);

    let module = Arc::new(Mutex::new(module));
    let workers = (0..4)
        .map(|worker_id| {
            let module = Arc::clone(&module);
            thread::spawn(move || {
                let mut host = HostRegistry::new();
                host.register_c_fn(
                    "transform",
                    host_transform as extern "C" fn(u64, u64) -> u64,
                );
                let mut registers = GuestRegisters::default();
                registers.gpr[0] = worker_id;
                module
                    .lock()
                    .unwrap()
                    .call_export_with_host("worker", registers, &mut host)
                    .unwrap()
                    .gpr[0]
            })
        })
        .collect::<Vec<_>>();
    let tls_sums = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        tls_sums,
        [
            32_349,
            1_086_626_758_237,
            2_173_253_484_125,
            3_259_880_210_013,
        ]
    );

    let mut registers = GuestRegisters::default();
    registers.gpr[..4].copy_from_slice(&tls_sums);
    let mut module = module.lock().unwrap();
    let summary = module.call_export("summary", registers).unwrap();
    assert_eq!(summary.gpr[0], 0x5BCC_1CFC_24D8_9136);
    assert_eq!(module.live_exception_count(), 0);
}

#[test]
fn ppm_image_pipeline_matches_reference_fingerprint() {
    let source = include_str!("../examples/programs/ppm_image_pipeline.kbcasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 0x33E0_F186_0F5E_3B65);
}

#[test]
fn ppm_image_pipeline_generates_avx2_aot_c() {
    let source = include_str!("../examples/programs/ppm_image_pipeline.kbcasm");
    let bytes = kestrel::assemble(source).unwrap();
    let module = kestrel::Module::parse(&bytes).unwrap();

    let generated = kestrel::aot::generate_c(&module).unwrap();
    assert!(generated.contains("_mm256_loadu_si256"));
    assert!(generated.contains("_mm256_storeu_si256"));
    assert!(generated.contains("r[2] / r[14]"));
}

#[test]
fn quantized_mlp_matches_reference_fingerprint() {
    let source = include_str!("../examples/programs/quantized_mlp.kbcasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 0x5A54_3978_AE9F_E4A5);
}

#[test]
fn quantized_mlp_generates_aot_c() {
    let source = include_str!("../examples/programs/quantized_mlp.kbcasm");
    let bytes = kestrel::assemble(source).unwrap();
    let module = kestrel::Module::parse(&bytes).unwrap();

    let generated = kestrel::aot::generate_c(&module).unwrap();
    assert!(generated.contains("static inline bool kbc_fn1"));
    assert!(generated.contains("r[12] << (r[7] & 63u)"));
}

#[test]
fn particle_simulation_matches_reference_fingerprint() {
    let source = include_str!("../examples/programs/particle_simulation.kbcasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 0xE8E8_6824_4A63_09D4);
}

#[test]
fn particle_simulation_generates_fp_aot_c() {
    let source = include_str!("../examples/programs/particle_simulation.kbcasm");
    let bytes = kestrel::assemble(source).unwrap();
    let module = kestrel::Module::parse(&bytes).unwrap();

    let generated = kestrel::aot::generate_c(&module).unwrap();
    assert!(generated.contains("fma("));
    assert!(generated.contains("sqrt("));
    assert!(generated.contains("nearbyint("));
}

#[test]
fn rle_kbcasm_generates_direct_aot_c() {
    let source = include_str!("../examples/programs/rle_codec.kbcasm");
    let bytes = kestrel::assemble(source).unwrap();
    let module = kestrel::Module::parse(&bytes).unwrap();

    let generated = kestrel::aot::generate_c(&module).unwrap();
    assert!(generated.contains("static inline bool kbc_fn0"));
    assert!(generated.contains("goto kbc_L"));
    assert!(generated.contains("printf(\"result=%016\" PRIx64"));
}

#[test]
fn aot_lowers_vector_logic_to_avx2_intrinsics() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.data
buffer:
  .zero 32
.end
.func main main_sig
  lea.global r1, buffer
  vload vr0, [r1 + 0]
  vload vr1, [r1 + 0]
  vand vr2, vr0, vr1
  vload.a vr3, [r1 + 0]
  vstore.a vr3, [r1 + 0]
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let module = kestrel::Module::parse(&bytes).unwrap();

    let generated = kestrel::aot::generate_c(&module).unwrap();
    assert!(generated.contains("_mm256_loadu_si256"));
    assert!(generated.contains("_mm256_and_si256"));
    assert!(generated.contains("_mm256_load_si256"));
    assert!(generated.contains("_mm256_store_si256"));
}

#[test]
fn cpu_instruction_conformance_runs_in_interpreter_and_generates_aot() {
    let source = include_str!("../examples/programs/cpu_instruction_conformance.kbcasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 594);
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c(&module).unwrap();
    assert!(generated.contains("_mm256_loadu_si256"));
}

#[test]
fn aot_rejects_unimplemented_opcodes() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.func main main_sig
  lea.func r1, helper
  call.ind r1, main_sig
  ret
.end
.func helper main_sig
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let module = kestrel::Module::parse(&bytes).unwrap();

    let error = kestrel::aot::generate_c(&module).unwrap_err();
    assert!(error.0.contains("opcode 0x08"));
}
