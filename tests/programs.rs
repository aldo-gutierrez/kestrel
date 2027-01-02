use std::sync::{Arc, Mutex};
use std::thread;

use kestrel::{
    GuestMemory, GuestRegisters, Host, HostRegistry, KbcError, Module, Signature, VerifiedModule,
};

#[allow(dead_code)]
#[path = "../examples/programs/ray_scene/ray_scene.rs"]
mod ray_scene_reference;

#[path = "support/arm64_vector_fastpaths.rs"]
mod arm64_vector_fastpaths;

#[test]
fn arm64_vector_fastpaths_cover_modes_widths_and_aliases() {
    let bytes = kestrel::assemble(&arm64_vector_fastpaths::source()).unwrap();
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 0x25c1_e70a_b2d8_6cfd);
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Arm64).unwrap();
    for intrinsic in [
        "kbc_arm_dot4(kbc_dot_a_",
        "kbc_arm_f32_to_i32_v256(vr[",
        "vcntq_u8(",
        "vmulq_u8(",
        "vqtbl1q_u8(",
        "vzip1q_u8(",
        "vuzp2q_u64(",
        "vaddvq_u32(",
    ] {
        assert!(generated.contains(intrinsic), "missing {intrinsic}");
    }

    let bytes = kestrel::assemble(&arm64_vector_fastpaths::conversion_source()).unwrap();
    assert_eq!(
        Module::parse(&bytes).unwrap().run().unwrap().r0,
        0x158e_6748_92ee_1605
    );
}

#[test]
fn arm64_ray_scene_uses_neon_f32_compare_and_broadcast() {
    let bytes = kestrel::assemble(include_str!(
        "../examples/programs/ray_scene/ray_scene.kasm"
    ))
    .unwrap();
    let module = Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Arm64).unwrap();

    assert!(generated.contains("vcltq_f32("));
    assert!(generated.contains("vcgtq_f32("));
    assert!(generated.contains("vdupq_n_u32((uint32_t)r["));
    assert!(!generated.contains("_mm256_cmp_ps("));
}

#[test]
fn arm64_optimized_integer_and_minmax_fixtures() {
    for (source, expected, intrinsics) in [
        (
            arm64_vector_fastpaths::optimization_source(),
            0x4a85_96b2_c9f8_1bc9,
            &[
                "vsubq_u16(",
                "vabsq_s16(",
                "vnegq_s16(",
                "vshlq_s64(",
                "vmovl_s8(",
                "vmovl_high_s8(",
                "vmovn_u16(",
            ][..],
        ),
        (
            arm64_vector_fastpaths::minmax_source(),
            0x2129_3a26_fefe_0c3d,
            &["kbc_arm_minmax_f32(vreinterpretq_u32_u8("][..],
        ),
    ] {
        let bytes = kestrel::assemble(&source).unwrap();
        let mut module = Module::parse(&bytes).unwrap();
        assert_eq!(module.run().unwrap().r0, expected);
        let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Arm64).unwrap();
        for intrinsic in intrinsics {
            assert!(generated.contains(intrinsic), "missing {intrinsic}");
        }
    }
}

#[test]
fn arm64_logic_and_checked_gather_fixtures() {
    let bytes = kestrel::assemble(&arm64_vector_fastpaths::logic_gather_source()).unwrap();
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 0xb5b3_9312_3163_3b4f);
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Arm64).unwrap();
    for intrinsic in [
        "vandq_u8(kbc_a_",
        "vorrq_u8(kbc_a_",
        "veorq_u8(kbc_a_",
        "vmvnq_u8(kbc_input_",
        "vreinterpretq_u8_u32(vaddq_u32(",
        "vqtbl2q_u8(kbc_gather_table_",
        "kbc_can_read(r[8], 32u)",
    ] {
        assert!(generated.contains(intrinsic), "missing {intrinsic}");
    }
    for (indices, base, constant_base, expected) in [
        (
            "gather_permutation",
            "gather_tail",
            false,
            "memory load is outside module memory",
        ),
        (
            "gather_negative",
            "scratch",
            false,
            "memory load is outside module memory",
        ),
        (
            "gather_permutation",
            "shift_count_max",
            true,
            "vector gather address overflows",
        ),
    ] {
        let source = arm64_vector_fastpaths::gather_trap_source(indices, base, constant_base);
        let bytes = kestrel::assemble(&source).unwrap();
        let error = Module::parse(&bytes).unwrap().run().unwrap_err();
        assert!(error.0.contains(expected));
    }
}

#[test]
fn arm64_vector_chains_multiply_and_shift() {
    let bytes = kestrel::assemble(&arm64_vector_fastpaths::vector_chain_source()).unwrap();
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 0xcfed_6d1a_50cb_8fc3);
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Arm64).unwrap();
    for intrinsic in [
        "kbc_mul_a_",
        "vshlq_s64(",
        "vandq_u64(",
        "vreinterpretq_u8_u32(vaddq_u32(",
        "kbc_can_read(",
        "kbc_can_write(",
    ] {
        assert!(generated.contains(intrinsic), "missing {intrinsic}");
    }
}

#[test]
fn arm64_isolated_i32_add_keeps_existing_lowering() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.func main main_sig
  vadd.i32.v128 vr3, vr1, vr2
  vextract.i32.v128 r0, vr3[0]
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let module = Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Arm64).unwrap();
    let body = generated
        .rsplit_once("static inline void kbc_fn0(")
        .unwrap()
        .1;
    assert!(body.contains("_mm256_add_epi32("));
    assert!(!body.contains("vaddq_u32("));
}

#[test]
fn arm64_v256_select_arithmetic_and_masked_memory_boundaries() {
    let bytes = kestrel::assemble(include_str!(
        "../examples/conformance/arm64_v256_boundaries.kasm"
    ))
    .unwrap();
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 1);
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Arm64).unwrap();
    for intrinsic in ["vbslq_u8(", "vmull_high_s8(", "vminvq_u32("] {
        assert!(generated.contains(intrinsic), "missing {intrinsic}");
    }

    for (source, error) in [
        (
            include_str!("../examples/conformance/arm64_v256_masked_load_trap.kasm"),
            "memory load is outside module memory",
        ),
        (
            include_str!("../examples/conformance/arm64_v256_masked_store_trap.kasm"),
            "memory store is outside writable module memory",
        ),
    ] {
        let bytes = kestrel::assemble(source).unwrap();
        assert!(
            Module::parse(&bytes)
                .unwrap()
                .run()
                .unwrap_err()
                .0
                .contains(error)
        );
    }
}

#[test]
fn arm64_v256_f16_and_bf16_exhaustive_roundtrip_matches_interpreter() {
    let bytes = kestrel::assemble(include_str!(
        "../examples/conformance/arm64_v256_fp16_exhaustive.kasm"
    ))
    .unwrap();
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 0x656c_1221_3ca5_53dd);
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Arm64).unwrap();
    assert!(generated.contains("kbc_arm_f16_widen_vector(vr["));
    assert!(generated.contains("kbc_arm_f16_narrow_vector(vr["));
    assert!(generated.contains("kbc_arm_bf16_widen("));
    assert!(generated.contains("kbc_arm_bf16_narrow("));
}

#[test]
fn arm64_v128_f16_and_bf16_exhaustive_roundtrip_matches_interpreter() {
    let bytes = kestrel::assemble(include_str!(
        "../examples/conformance/arm64_v128_fp16_exhaustive.kasm"
    ))
    .unwrap();
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 0x867a_34a6_0bcc_62a5);
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Arm64).unwrap();
    assert!(generated.contains("kbc_arm_f16_widen_vector(vr["));
    assert!(generated.contains("kbc_arm_f16_narrow_vector(vr["));
    assert!(generated.contains("kbc_arm_bf16_widen("));
    assert!(generated.contains("kbc_arm_bf16_narrow("));
}

#[test]
fn arm64_v128_selection_and_conversion_boundaries_match_interpreter() {
    let bytes = kestrel::assemble(include_str!(
        "../examples/conformance/arm64_v128_boundaries.kasm"
    ))
    .unwrap();
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 1);
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Arm64).unwrap();
    for intrinsic in [
        "vbslq_u8(",
        "vcvtq_s32_f32(",
        "vcvtq_u32_f32(",
        "vcvtq_f32_s32(",
        "vcvtq_f32_u32(",
        "vaddq_u8(",
        "vaddq_u16(",
        "vminvq_u32(",
    ] {
        assert!(generated.contains(intrinsic), "missing {intrinsic}");
    }
    for (source, error) in [
        (
            include_str!("../examples/conformance/arm64_v128_masked_load_trap.kasm"),
            "memory load is outside module memory",
        ),
        (
            include_str!("../examples/conformance/arm64_v128_masked_store_trap.kasm"),
            "memory store is outside writable module memory",
        ),
    ] {
        let bytes = kestrel::assemble(source).unwrap();
        assert!(
            Module::parse(&bytes)
                .unwrap()
                .run()
                .unwrap_err()
                .0
                .contains(error)
        );
    }
}

#[test]
fn aot_direct_calls_preserve_state_and_unwind_without_full_snapshots() {
    let bytes =
        kestrel::assemble(include_str!("../examples/conformance/aot_call_state.kasm")).unwrap();
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 1);
    for cpu in [kestrel::aot::AotCpu::Arm64, kestrel::aot::AotCpu::Sse2] {
        let generated = kestrel::aot::generate_c_for(&module, cpu).unwrap();
        assert!(!generated.contains("kbc_saved_vr_"));
    }
}

#[test]
fn vector_ray_scene_matches_reference_image() {
    struct SceneHost {
        images: Vec<Vec<u8>>,
        camera_x: f32,
    }
    impl Host for SceneHost {
        fn call_import(
            &mut self,
            name: &str,
            _signature: &Signature,
            registers: &mut GuestRegisters,
            memory: &mut GuestMemory<'_>,
        ) -> Result<(), KbcError> {
            registers.gpr[0] = match name {
                "kbc_host_camera_x" => self.camera_x.to_bits() as u64,
                "kbc_host_camera_y" => 0.0f32.to_bits() as u64,
                "kbc_host_camera_scale" => (1.0f32 / 64.0).to_bits() as u64,
                "kbc_host_write_image" => {
                    self.images
                        .push(memory.read_bytes(registers.gpr[0], 320 * 180 * 3)?.to_vec());
                    1
                }
                "kbc_host_next_camera" if self.images.len() == 1 => {
                    self.camera_x = 0.25;
                    1
                }
                "kbc_host_next_camera" => 0,
                _ => return Err(KbcError(format!("unexpected scene import {name}"))),
            };
            Ok(())
        }
    }

    let bytes = kestrel::assemble(include_str!(
        "../examples/programs/ray_scene/ray_scene.kasm"
    ))
    .unwrap();
    let disassembled = kestrel::disassemble(&bytes).unwrap();
    assert!(disassembled.contains("(ptr, v256, v256)"));
    assert!(!disassembled.contains(".v128"));
    for register in 0..3 {
        assert!(disassembled.contains(&format!("vextract.i32 r6, vr{register}[7]")));
    }
    let mut module = Module::parse(&bytes).unwrap();
    let mut host = SceneHost {
        images: Vec::new(),
        camera_x: 0.0,
    };
    assert_eq!(module.run_with_host(&mut host).unwrap().r0, 0);
    assert_eq!(host.images.len(), 2);
    assert_ne!(host.images[0], host.images[1]);
    let image = &host.images[0];
    let expected = ray_scene_reference::render(&ray_scene_reference::Camera::default());
    assert_eq!(image.len(), expected.len());
    for (index, (&actual, &reference)) in image.iter().zip(&expected).enumerate() {
        assert!(
            actual.abs_diff(reference) <= 1,
            "pixel byte {index}: KBC {actual}, reference {reference}"
        );
    }
    assert!(
        image
            .chunks_exact(3)
            .filter(|pixel| pixel[0] > 100 && u16::from(pixel[0]) > u16::from(pixel[1]) * 2)
            .count()
            > 1000
    );
    assert!(
        image
            .chunks_exact(3)
            .filter(|pixel| pixel[1] > 100 && u16::from(pixel[1]) > u16::from(pixel[0]) * 2)
            .count()
            > 1000
    );
    assert!(
        image
            .chunks_exact(3)
            .filter(|pixel| pixel[2] > 100 && u16::from(pixel[2]) > u16::from(pixel[0]) * 2)
            .count()
            > 1000
    );
    assert!(
        image
            .chunks_exact(3)
            .filter(|pixel| *pixel == [30, 35, 46])
            .count()
            > 1000
    );
}

#[test]
fn invoice_variants_assemble_identically_and_generate_native_boundaries() {
    let c = include_str!("../examples/programs/invoices/invoices_c.kasm");
    let rust = include_str!("../examples/programs/invoices/invoices_rust.kasm");
    assert_eq!(c, rust);
    let module = Module::parse(&kestrel::assemble(c).unwrap()).unwrap();
    for cpu in [kestrel::aot::AotCpu::Arm64, kestrel::aot::AotCpu::Sse2] {
        let generated = kestrel::aot::generate_c_for(&module, cpu).unwrap();
        assert!(generated.contains("uint64_t kbc_export_invoice_worker("));
        assert!(generated.contains("r[0] = kbc_host_run(r[0], r[1]);"));
    }
}

#[test]
fn aot_rejects_unsupported_host_signatures() {
    let source = r#"
        .sig main_sig () -> (u64)
        .sig host_sig extern_c (f64) -> (u64)
        .entry main
        .import "kbc_host_bad" host_sig
        .func main main_sig
          call.ffi kbc_host_bad
          ret
        .end
    "#;
    let module = Module::parse(&kestrel::assemble(source).unwrap()).unwrap();
    assert!(
        kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Arm64)
            .unwrap_err()
            .0
            .contains("u64 arguments")
    );
}

extern "C" fn host_transform(worker_id: u64, job_index: u64) -> u64 {
    (worker_id << 32) | job_index
}

#[test]
fn verified_program_instances_execute_with_independent_globals() {
    let bytes = kestrel::assemble(
        r#"
        .sig main_sig () -> (u64)
        .entry main
        .data
        counter:
          .u64 7
        .end
        .func main main_sig
          lea.global r1, counter
          ld.u64 r0, [r1]
          addi r0, r0, 1
          st.u64 r0, [r1]
          ret
        .end
        "#,
    )
    .unwrap();
    let program = VerifiedModule::parse(&bytes).unwrap();
    let mut first = program.instantiate().unwrap();
    let mut second = program.instantiate().unwrap();
    assert_eq!(first.run().unwrap().r0, 8);
    assert_eq!(first.run().unwrap().r0, 9);
    assert_eq!(second.run().unwrap().r0, 8);
}

#[test]
fn vector_roundeven_preserves_negative_zero() {
    let bytes = kestrel::assemble(include_str!(
        "../examples/conformance/vector_roundeven.kasm"
    ))
    .unwrap();
    assert_eq!(
        Module::parse(&bytes).unwrap().run().unwrap().r0,
        0x1_0000_0000
    );
}

#[test]
fn rle_kasm_matches_reference_fingerprint() {
    let source = include_str!("../examples/programs/rle_codec/rle_codec.kasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 0xE89F_51CD_734C_9025);
}

#[test]
fn extended_multiply_conformance_covers_all_avx2_forms() {
    let source = include_str!("../examples/conformance/extmul_conformance.kasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 1);

    let generated =
        kestrel::aot::generate_c_for(&Module::parse(&bytes).unwrap(), kestrel::aot::AotCpu::Avx2)
            .unwrap();
    for intrinsic in [
        "_mm256_cvtepi8_epi16",
        "_mm256_cvtepu8_epi16",
        "_mm256_cvtepi16_epi32",
        "_mm256_cvtepu16_epi32",
        "_mm256_cvtepi32_epi64",
        "_mm256_cvtepu32_epi64",
        "_mm256_mul_epi32",
        "_mm256_mul_epu32",
    ] {
        assert!(generated.contains(intrinsic), "missing {intrinsic}");
    }
}

#[test]
fn pairwise_extended_add_example_matches_expected_lanes() {
    let source = include_str!("../examples/instructions/pairwise_extadd.kasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = Module::parse(&bytes).unwrap();
    assert_eq!(module.version(), (1, 0));
    assert_eq!(module.run().unwrap().r0, 1);
    let text = kestrel::disassemble(&bytes).unwrap();
    assert!(text.contains("vextadd.pair.s.i8.v128"));
    assert!(text.contains("vextadd.pair.u.i8 vr7, vr1"));
    assert!(text.contains("vextadd.pair.s.i16 vr7, vr1"));
    assert!(text.contains("vextadd.pair.u.i16.v128"));
    assert_eq!(kestrel::assemble(&text).unwrap(), bytes);
    let generated =
        kestrel::aot::generate_c_for(&Module::parse(&bytes).unwrap(), kestrel::aot::AotCpu::Avx2)
            .unwrap();
    assert!(generated.contains("_mm_maddubs_epi16"));
    assert!(generated.contains("_mm_madd_epi16"));
    assert!(generated.contains("_mm256_maddubs_epi16"));
    assert!(generated.contains("_mm256_madd_epi16"));

    let v256_source = "\
.sig main_sig () -> (u64)
.entry main
.func main main_sig
  vextadd.pair.s.i8 vr3, vr1
  vextadd.pair.u.i8 vr4, vr1
  vextadd.pair.s.i16 vr5, vr1
  vextadd.pair.u.i16 vr6, vr1
  ret
.end
";
    let v256_bytes = kestrel::assemble(v256_source).unwrap();
    let v256_c = kestrel::aot::generate_c_for(
        &Module::parse(&v256_bytes).unwrap(),
        kestrel::aot::AotCpu::Avx2,
    )
    .unwrap();
    assert!(v256_c.contains("_mm256_maddubs_epi16"));
    assert!(v256_c.contains("_mm256_madd_epi16"));
}

#[test]
fn qmath_examples_generate_avx2_hardware_intrinsics() {
    let q15_bytes =
        kestrel::assemble(include_str!("../examples/instructions/q15mulr_sat.kasm")).unwrap();
    let q15_c = kestrel::aot::generate_c_for(
        &Module::parse(&q15_bytes).unwrap(),
        kestrel::aot::AotCpu::Avx2,
    )
    .unwrap();
    assert!(q15_c.contains("_mm_mulhrs_epi16"));

    let dot_bytes =
        kestrel::assemble(include_str!("../examples/instructions/i16_dot.kasm")).unwrap();
    let dot_c = kestrel::aot::generate_c_for(
        &Module::parse(&dot_bytes).unwrap(),
        kestrel::aot::AotCpu::Avx2,
    )
    .unwrap();
    assert!(dot_c.contains("_mm_madd_epi16"));

    let v256_bytes = kestrel::assemble(include_str!(
        "../examples/conformance/qmath_conformance.kasm"
    ))
    .unwrap();
    let mut v256_module = Module::parse(&v256_bytes).unwrap();
    assert_eq!(v256_module.run().unwrap().r0, 1);
    let v256_c = kestrel::aot::generate_c_for(
        &Module::parse(&v256_bytes).unwrap(),
        kestrel::aot::AotCpu::Avx2,
    )
    .unwrap();
    assert!(v256_c.contains("_mm256_mulhrs_epi16"));
    assert!(v256_c.contains("_mm256_madd_epi16"));
}

#[test]
fn qmath_examples_generate_avx2_intrinsics() {
    let q15_bytes =
        kestrel::assemble(include_str!("../examples/instructions/q15mulr_sat.kasm")).unwrap();
    let q15_c = kestrel::aot::generate_c_for(
        &Module::parse(&q15_bytes).unwrap(),
        kestrel::aot::AotCpu::Avx2,
    )
    .unwrap();
    assert!(q15_c.contains("_mm_mulhrs_epi16"));

    let dot_bytes =
        kestrel::assemble(include_str!("../examples/instructions/i16_dot.kasm")).unwrap();
    let dot_c = kestrel::aot::generate_c_for(
        &Module::parse(&dot_bytes).unwrap(),
        kestrel::aot::AotCpu::Avx2,
    )
    .unwrap();
    assert!(dot_c.contains("_mm_madd_epi16"));

    let v256_source = "\
.sig main_sig () -> (u64)
.entry main
.func main main_sig
  vq15mulr.sat.i16 vr3, vr1, vr2
  vdot2.i16.s vr4, vr1, vr2
  ret
.end
";
    let v256_bytes = kestrel::assemble(v256_source).unwrap();
    let v256_c = kestrel::aot::generate_c_for(
        &Module::parse(&v256_bytes).unwrap(),
        kestrel::aot::AotCpu::Avx2,
    )
    .unwrap();
    assert!(v256_c.contains("_mm256_mulhrs_epi16"));
    assert!(v256_c.contains("_mm256_madd_epi16"));
}

#[test]
fn host_integration_matches_reference_fingerprint() {
    let source = include_str!("../examples/programs/host_integration/host_integration.kasm");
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
    let source = include_str!("../examples/programs/ppm-image-pipeline/ppm_image_pipeline.kasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 0x33E0_F186_0F5E_3B65);
}

#[test]
fn ppm_image_pipeline_generates_avx2_aot_c() {
    let source = include_str!("../examples/programs/ppm-image-pipeline/ppm_image_pipeline.kasm");
    let bytes = kestrel::assemble(source).unwrap();
    let module = kestrel::Module::parse(&bytes).unwrap();

    let generated = kestrel::aot::generate_c(&module).unwrap();
    assert!(generated.contains("_mm256_loadu_si256"));
    assert!(generated.contains("_mm256_storeu_si256"));
    assert!(generated.contains("r[2] / r[14]"));
}

#[test]
fn quantized_mlp_matches_reference_fingerprint() {
    let source = include_str!("../examples/programs/quantized_mlp/quantized_mlp.kasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 0x5A54_3978_AE9F_E4A5);
}

#[test]
fn quantized_mlp_generates_aot_c() {
    let source = include_str!("../examples/programs/quantized_mlp/quantized_mlp.kasm");
    let bytes = kestrel::assemble(source).unwrap();
    let module = kestrel::Module::parse(&bytes).unwrap();

    let generated = kestrel::aot::generate_c(&module).unwrap();
    assert!(generated.contains("static inline void kbc_fn1"));
    assert!(generated.contains("r[12] << (r[7] & 63u)"));
}

#[test]
fn particle_simulation_matches_reference_fingerprint() {
    let source = include_str!("../examples/programs/particle_simulation/particle_simulation.kasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 0xE8E8_6824_4A63_09D4);
}

#[test]
fn particle_simulation_generates_fp_aot_c() {
    let source = include_str!("../examples/programs/particle_simulation/particle_simulation.kasm");
    let bytes = kestrel::assemble(source).unwrap();
    let module = kestrel::Module::parse(&bytes).unwrap();

    let generated = kestrel::aot::generate_c(&module).unwrap();
    assert!(generated.contains("fma("));
    assert!(generated.contains("sqrt("));
    assert!(generated.contains("nearbyint("));
}

#[test]
fn rle_kasm_generates_direct_aot_c() {
    let source = include_str!("../examples/programs/rle_codec/rle_codec.kasm");
    let bytes = kestrel::assemble(source).unwrap();
    let module = kestrel::Module::parse(&bytes).unwrap();

    let generated = kestrel::aot::generate_c(&module).unwrap();
    assert!(generated.contains("static inline void kbc_fn0"));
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

    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Avx2).unwrap();
    assert!(generated.contains("_mm256_loadu_si256"));
    assert!(generated.contains("_mm256_and_si256"));
    assert!(generated.contains("_mm256_load_si256"));
    assert!(generated.contains("_mm256_store_si256"));
}

#[test]
fn v128_width_fixture_matches_interpreter_and_generates_width_limited_aot() {
    let source = include_str!("../examples/conformance/v128_width.kasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();
    assert_eq!(module.run().unwrap().r0, 569);

    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c(&module).unwrap();
    assert!(generated.contains("memcpy(vr[1], kbc_rodata + 32u, 16u)"));
    assert!(generated.contains("memcpy(kbc_ptr_7, vr[6], 16u)"));
    assert!(generated.contains("memset(vr[7] + 16u, 0, 16u)"));
    assert!(generated.contains("_mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7)"));
    assert!(generated.contains("kbc_lane_16 < 4u"));
    assert!(generated.contains("kbc_call_vr[0] + 16u"));
    assert!(generated.contains("kbc_call_vr[1] + 16u"));
    assert!(generated.contains("_mm256_set1_epi32((int)~3u)"));
    assert!(generated.contains("kbc_gather_indices_22"));
    assert!(generated.contains("kbc_dot_a_25"));
    assert!(generated.contains("_mm256_fmadd_ps"));
}

#[test]
fn aot_lowers_i64_minmax_and_abs_with_avx2() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.func main main_sig
  addi r1, r0, -123
  addi r2, r0, 456
  vbroadcast.i64 vr1, r1
  vbroadcast.i64 vr2, r2
  vmin.i64 vr3, vr1, vr2
  vmin.u64 vr4, vr1, vr2
  vmax.i64 vr5, vr1, vr2
  vmax.u64 vr6, vr1, vr2
  vabs.i64 vr7, vr1
  vextract.u64 r0, vr6[0]
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, (-123i64) as u64);
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Avx2).unwrap();
    assert_eq!(generated.matches("_mm256_cmpgt_epi64").count(), 5);
    assert!(generated.contains("_mm256_xor_si256"));
    assert!(generated.contains("_mm256_sub_epi64"));
    assert!(generated.contains("Scalar fallback retained for reference"));
}

#[test]
fn aot_lowers_float_minmax_with_avx2_nan_and_zero_fixes() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.rodata
  .align 32
vector_a:
  .u32 2143289345, 2147483648, 2143289345, 2147483648, 0, 0, 0, 0
vector_b:
  .u32 1080033280, 0, 2143363909, 0, 2147483648, 0, 0, 0
.end
.func main main_sig
  vload.const vr1, vector_a
  vload.const vr2, vector_b
  vmin.f32 vr3, vr1, vr2
  vmax.f32 vr4, vr1, vr2
  vextract.f32 r0, vr3[3]
  vextract.f32 r1, vr4[3]
  or r0, r0, r1
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, u64::from((-0.0f32).to_bits()));
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Avx2).unwrap();
    assert!(generated.contains("_CMP_UNORD_Q"));
    assert!(generated.contains("_mm256_blendv_ps"));
    assert!(generated.contains("_mm256_or_si256"));
    assert!(generated.contains("_mm256_and_si256"));
    assert!(generated.contains("Scalar fallback retained for reference"));
}

#[test]
fn aot_lowers_i64_variable_arithmetic_shift_with_avx2() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.rodata
  .align 32
values:
  .i64 -8, -4, 4, 8
counts:
  .u64 1, 2, 1, 0
.end
.func main main_sig
  vload.const vr1, values
  vload.const vr2, counts
  vshift.vr.sra.i64 vr0, vr1, vr2
  addi r3, r0, 1
  vshift.gpr.sra.i64 vr4, vr1, r3
  vextract.i64 r0, vr0[0]
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, (-4i64) as u64);
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Avx2).unwrap();
    assert!(generated.contains("_mm256_srlv_epi64"));
    assert!(generated.contains("_mm256_srl_epi64"));
    assert!(generated.contains("_mm256_andnot_si256"));
    assert!(generated.contains("Scalar fallback retained for reference"));
}

#[test]
fn aot_lowers_vunzip_and_narrow_reverse_with_avx2() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.rodata
  .align 32
bytes_a:
  .bytes 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16
  .bytes 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32
bytes_b:
  .bytes 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116
  .bytes 117, 118, 119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132
words_a:
  .i16 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16
words_b:
  .i16 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116
.end
.func main main_sig
  vload.const vr1, bytes_a
  vload.const vr2, bytes_b
  vunzip.lo.i8 vr3, vr1, vr2
  vreverse.i8 vr4, vr1
  vextract.u8 r1, vr3[8]
  vextract.u8 r2, vr4[0]
  vload.const vr5, words_a
  vload.const vr6, words_b
  vunzip.lo.i16 vr7, vr5, vr6
  vreverse.i16 vr8, vr5
  vextract.u16 r3, vr7[4]
  vextract.u16 r4, vr8[0]
  add r0, r1, r2
  add r0, r0, r3
  add r0, r0, r4
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 250);
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Avx2).unwrap();
    assert!(generated.contains("_mm256_shuffle_epi8"));
    assert!(generated.contains("_mm256_or_si256"));
    assert!(generated.contains("_mm256_permute2x128_si256"));
    assert!(generated.contains("Scalar fallback retained for reference"));
}

#[test]
fn cpu_instruction_conformance_runs_in_interpreter_and_generates_aot() {
    let source = include_str!("../examples/conformance/cpu_instruction_conformance.kasm");
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 594);
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Avx2).unwrap();
    assert!(generated.contains("_mm256_loadu_si256"));
    assert!(generated.contains("_mm256_madd_epi16"));
    assert!(generated.contains("Scalar fallback retained for reference"));
}

#[test]
fn aot_lowers_vdot4_modes_with_avx2() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.rodata
  .align 32
vector_a:
  .bytes 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128
  .bytes 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128
vector_b:
  .bytes 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128
  .bytes 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128, 128
signed_acc:
  .i32 2147483637, 0, 0, 0, 0, 0, 0, 0
unsigned_acc:
  .i32 -11, 0, 0, 0, 0, 0, 0, 0
.end
.func main main_sig
  vload.const vr1, vector_a
  vload.const vr2, vector_b
  vload.const vr3, signed_acc
  vload.const vr4, unsigned_acc
  vdot4.s8s8.sat vr5, vr1, vr2, vr3
  vdot4.u8u8.sat vr6, vr1, vr2, vr4
  vdot4.u8s8.wrap vr7, vr1, vr2, vr3
  vextract.i32 r1, vr5[0]
  vextract.i32 r2, vr6[0]
  vextract.i32 r3, vr7[0]
  add r0, r0, r1
  add r0, r0, r2
  add r0, r0, r3
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 8_589_869_043);
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Avx2).unwrap();
    assert!(generated.contains("_mm256_madd_epi16"));
    assert!(generated.contains("_mm256_set1_epi32(131072)"));
    assert!(generated.contains("_mm256_srai_epi32"));
}

#[test]
fn aot_lowers_i8_and_i64_vector_multiply_with_avx2() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.rodata
  .align 32
bytes_a:
  .bytes 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16
  .bytes 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32
bytes_b:
  .bytes 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17
  .bytes 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17
words_a:
  .u64 4294967299, 4, 5, 6
words_b:
  .u64 8589934597, 6, 7, 8
.end
.func main main_sig
  vload.const vr1, bytes_a
  vload.const vr2, bytes_b
  vmul.i8 vr3, vr1, vr2
  vmul.u8 vr4, vr1, vr2
  vload.const vr5, words_a
  vload.const vr6, words_b
  vmul.i64 vr7, vr5, vr6
  vmul.u64 vr8, vr5, vr6
  vextract.i8 r1, vr3[0]
  vextract.u8 r2, vr4[0]
  vextract.u8 r3, vr3[8]
  vextract.u8 r4, vr3[16]
  vextract.i64 r5, vr7[0]
  vextract.u64 r6, vr8[0]
  add r0, r0, r1
  add r0, r0, r2
  add r0, r0, r3
  add r0, r0, r4
  add r0, r0, r5
  add r0, r0, r6
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 94_489_280_762);
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Avx2).unwrap();
    assert!(generated.contains("_mm256_packus_epi16"));
    assert!(generated.contains("_mm256_mul_epu32"));
    assert!(generated.contains("_mm256_slli_epi64"));
    assert!(generated.contains("Scalar fallback retained for reference"));
}

#[test]
fn aot_lowers_integer_vector_reductions_with_avx2() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.rodata
  .align 32
vector_input:
  .bytes 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1
  .bytes 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1
.end
.func main main_sig
  vload.const vr1, vector_input
  vreduce.add.i8 vr2, vr1
  vreduce.min.u8 vr3, vr1
  vreduce.max.i64 vr4, vr1
  vreduce.xor.i32 vr5, vr1
  vreduce.and.i16 vr6, vr1
  vreduce.or.u16 vr7, vr1
  vreduce.max.u32 vr8, vr1
  vextract.u8 r0, vr3[0]
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 1);
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Avx2).unwrap();
    assert!(generated.contains("_mm256_shuffle_epi8"));
    assert!(generated.contains("_mm256_permute2x128_si256"));
    assert!(generated.contains("_mm256_min_epu8"));
    assert!(generated.contains("_mm256_and_si256"));
    assert!(generated.contains("_mm256_or_si256"));
    assert!(generated.contains("_mm256_max_epu32"));
    assert!(generated.contains("_mm256_cmpgt_epi64"));
    assert!(generated.contains("Scalar fallback retained for reference"));
}

#[test]
fn aot_lowers_wide_vector_averages_with_avx2() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.rodata
  .align 32
i32_a:
  .i32 -2147483648, 2147483647, -3, 4, 0, 1, -1, 7
i32_b:
  .i32 2147483647, -2147483648, 0, -4, 1, 2, 1, -7
u32_a:
  .u32 4294967295, 0, 1, 2, 3, 4, 5, 6
u32_b:
  .u32 0, 1, 2, 3, 4, 5, 6, 7
i64_a:
  .i64 -9223372036854775808, 9223372036854775807, -3, 4
i64_b:
  .i64 9223372036854775807, -9223372036854775808, 0, -4
u64_a:
  .u64 18446744073709551615, 0, 1, 2
u64_b:
  .u64 0, 1, 2, 3
.end
.func main main_sig
  vload.const vr1, i32_a
  vload.const vr2, i32_b
  vavg.i32 vr3, vr1, vr2
  vextract.i32 r1, vr3[0]
  vload.const vr1, u32_a
  vload.const vr2, u32_b
  vavg.u32 vr4, vr1, vr2
  vextract.u32 r2, vr4[0]
  vload.const vr1, i64_a
  vload.const vr2, i64_b
  vavg.i64 vr5, vr1, vr2
  vextract.i64 r3, vr5[0]
  vload.const vr1, u64_a
  vload.const vr2, u64_b
  vavg.u64 vr6, vr1, vr2
  vextract.u64 r4, vr6[0]
  add r0, r0, r1
  add r0, r0, r2
  add r0, r0, r3
  add r0, r0, r4
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 9_223_372_039_002_259_456);
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c(&module).unwrap();
    assert!(generated.contains("_mm256_srai_epi32"));
    assert!(generated.contains("_mm256_srli_epi32"));
    assert!(generated.contains("_mm256_cmpgt_epi64"));
    assert!(generated.contains("_mm256_srli_epi64"));
    assert!(generated.contains("Scalar fallback retained for reference"));
}

#[test]
fn aot_lowers_vfma_variants_with_fma3() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.rodata
  .align 32
ones_f32:
  .u32 1065353216, 1065353216, 1065353216, 1065353216, 1065353216, 1065353216, 1065353216, 1065353216
ones_f64:
  .u64 4607182418800017408, 4607182418800017408, 4607182418800017408, 4607182418800017408
zero_vector:
  .zero 32
.end
.func main main_sig
  vload.const vr1, ones_f32
  vload.const vr2, ones_f32
  vload.const vr3, zero_vector
  vfmadd.f32 vr3, vr1, vr2, vr3
  vfmsub.f32 vr3, vr1, vr2, vr3
  vfnmadd.f32 vr3, vr1, vr2, vr3
  vfnmsub.f32 vr3, vr1, vr2, vr3
  vload.const vr4, ones_f64
  vload.const vr5, ones_f64
  vload.const vr6, zero_vector
  vfmadd.f64 vr6, vr4, vr5, vr6
  vfmsub.f64 vr6, vr4, vr5, vr6
  vfnmadd.f64 vr6, vr4, vr5, vr6
  vfnmsub.f64 vr6, vr4, vr5, vr6
  vextract.f64 r0, vr6[0]
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 0);
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c(&module).unwrap();
    for intrinsic in [
        "_mm256_fmadd_ps",
        "_mm256_fmsub_ps",
        "_mm256_fnmadd_ps",
        "_mm256_fnmsub_ps",
        "_mm256_fmadd_pd",
        "_mm256_fmsub_pd",
        "_mm256_fnmadd_pd",
        "_mm256_fnmsub_pd",
    ] {
        assert!(generated.contains(intrinsic), "missing {intrinsic}");
    }
    assert!(generated.contains("Scalar fallback retained for reference"));
}

#[test]
fn aot_lowers_f16_and_bf16_conversion_paths_with_avx2() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.rodata
  .align 32
ones:
  .u32 1065353216, 1065353216, 1065353216, 1065353216, 1065353216, 1065353216, 1065353216, 1065353216
.end
.func main main_sig
  vload.const vr1, ones
  vload.const vr2, ones
  vcvt.narrow.f16 vr3, vr1, vr2
  vcvt.narrow.bf16 vr4, vr1, vr2
  vcvt.widen.lo.f16 vr5, vr3
  vcvt.widen.hi.f16 vr6, vr3
  vcvt.widen.lo.bf16 vr7, vr4
  vcvt.widen.hi.bf16 vr8, vr4
  vextract.f32 r1, vr5[0]
  vextract.f32 r2, vr6[0]
  vextract.f32 r3, vr7[0]
  vextract.f32 r4, vr8[0]
  add r0, r1, r2
  add r0, r0, r3
  add r0, r0, r4
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 4_261_412_864);
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Avx2).unwrap();
    assert!(generated.contains("_mm256_cvtps_ph"));
    assert!(generated.contains("_mm256_cvtph_ps"));
    assert!(generated.contains("_mm256_cvtepu16_epi32"));
    assert!(generated.contains("_mm256_packs_epi32"));
    assert!(generated.contains("Scalar fallback retained for reference"));
}

#[test]
fn aot_lowers_wide_integer_float_conversions_with_avx2() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.rodata
  .align 32
integers32:
  .u32 0, 1, 2147483647, 2147483648, 2147483649, 4294967295, 33554437, 16777217
integers64:
  .i64 -9223372036854775808, 9223372036854775807, -9007199254740993, 9007199254740993
unsigned64:
  .u64 0, 18446744073709551615, 9007199254740993, 18446744073709549568
floats32:
  .u32 2143289345, 2139095040, 4286578688, 1325400064, 3472883712, 1072902963, 3217031168, 1333788672
floats64:
  .f64 -9223372036854775808.0, 9223372036854775808.0, -1.9, 1.9
.end
.func main main_sig
  vload.const vr1, integers32
  vcvt.i2f.u.f32 vr2, vr1
  vload.const vr3, integers64
  vcvt.i2f.s.f64 vr4, vr3
  vload.const vr5, unsigned64
  vcvt.i2f.u.f64 vr6, vr5
  vload.const vr7, floats32
  vcvt.f2i.sat.s.f32 vr8, vr7
  vcvt.f2i.sat.u.f32 vr9, vr7
  vload.const vr10, floats64
  vcvt.f2i.sat.s.f64 vr11, vr10
  vcvt.f2i.sat.u.f64 vr12, vr10
  vextract.i32 r0, vr8[3]
  vextract.u32 r1, vr9[7]
  add r0, r0, r1
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, 6_442_450_942);
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c_for(&module, kestrel::aot::AotCpu::Avx2).unwrap();
    assert!(generated.contains("_mm256_mul_ps"));
    assert!(generated.contains("_mm256_cvtepu32_epi64"));
    assert!(generated.contains("_mm256_cvttps_epi32"));
    assert!(generated.contains("_mm256_cvtepi32_pd"));
    assert!(generated.contains("Scalar fallback retained for reference"));
}

#[test]
fn aot_lowers_integer_narrowing_with_avx2() {
    let source = "\
.sig main_sig () -> (u64)
.entry main
.rodata
  .align 32
u16_a:
  .u16 65535, 32768, 255, 256, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12
u16_b:
  .u16 65534, 32769, 256, 255, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24
u32_a:
  .u32 4294967295, 2147483648, 65535, 65536, 5, 6, 7, 8
u32_b:
  .u32 2147483648, 4294967295, 65536, 65535, 9, 10, 11, 12
u64_a:
  .u64 18446744073709551615, 9223372036854775808, 4294967296, 0
u64_b:
  .u64 9223372036854775808, 18446744073709551615, 0, 4294967296
.end
.func main main_sig
  vload.const vr1, u16_a
  vload.const vr2, u16_b
  vcvt.narrow.wrap.u16 vr3, vr1, vr2
  vcvt.narrow.sat.u16 vr4, vr1, vr2
  vload.const vr1, u32_a
  vload.const vr2, u32_b
  vcvt.narrow.wrap.u32 vr5, vr1, vr2
  vcvt.narrow.sat.u32 vr6, vr1, vr2
  vload.const vr1, u64_a
  vload.const vr2, u64_b
  vcvt.narrow.wrap.u64 vr7, vr1, vr2
  vcvt.narrow.sat.u64 vr8, vr1, vr2
  vextract.u32 r0, vr8[0]
  ret
.end
";
    let bytes = kestrel::assemble(source).unwrap();
    let mut module = kestrel::Module::parse(&bytes).unwrap();

    assert_eq!(module.run().unwrap().r0, u32::MAX as u64);
    let module = kestrel::Module::parse(&bytes).unwrap();
    let generated = kestrel::aot::generate_c(&module).unwrap();
    assert!(generated.contains("_mm256_packus_epi16"));
    assert!(generated.contains("_mm256_min_epu16"));
    assert!(generated.contains("_mm256_packus_epi32"));
    assert!(generated.contains("_mm256_min_epu32"));
    assert!(generated.contains("_mm256_permutevar8x32_epi32"));
    assert!(generated.contains("Scalar fallback retained for reference"));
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
