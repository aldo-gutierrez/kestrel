pub(crate) fn emit_header(output: &mut String) {
    output.push_str(include_str!("aot_arm64.h"));
    output.push_str(include_str!("aot_x86_avx_compat.h"));
    output.push_str(include_str!("aot_x86_sse41_compat.h"));
    output.push_str(include_str!("aot_x86_sse2_compat.h"));
}
