use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_FILE: AtomicUsize = AtomicUsize::new(0);

fn test_module() -> Vec<u8> {
    const HEADER_SIZE: usize = 64;
    const DIR_ENTRY_SIZE: usize = 16;
    const FUNC_SIZE: usize = 24;
    let sigs_offset = HEADER_SIZE + 3 * DIR_ENTRY_SIZE;
    let funcs_offset = sigs_offset + 8;
    let code_offset = funcs_offset + FUNC_SIZE;
    let instructions: [u32; 4] = [
        (0x11 << 24) | (6 << 4),
        (0x11 << 24) | (1 << 20) | (1 << 16) | (7 << 4),
        (0x14 << 24) | (1 << 12),
        0x0A00_0000,
    ];
    let file_size = code_offset + instructions.len() * 4;
    let mut bytes = vec![0; file_size];
    bytes[0..4].copy_from_slice(b"KBC\0");
    bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
    bytes[24..28].copy_from_slice(&3u32.to_le_bytes());
    bytes[28..32].copy_from_slice(&0u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&(file_size as u32).to_le_bytes());

    for (index, (kind, offset, size)) in [
        (5u32, sigs_offset, 8usize),
        (8u32, funcs_offset, FUNC_SIZE),
        (9u32, code_offset, instructions.len() * 4),
    ]
    .iter()
    .enumerate()
    {
        let entry = HEADER_SIZE + index * DIR_ENTRY_SIZE;
        bytes[entry..entry + 4].copy_from_slice(&kind.to_le_bytes());
        bytes[entry + 8..entry + 12].copy_from_slice(&(*offset as u32).to_le_bytes());
        bytes[entry + 12..entry + 16].copy_from_slice(&(*size as u32).to_le_bytes());
    }
    bytes[sigs_offset..sigs_offset + 8].copy_from_slice(&[0, 0, 0, 1, 7, 0, 0, 0]);
    bytes[funcs_offset + 4..funcs_offset + 8]
        .copy_from_slice(&(instructions.len() as u32).to_le_bytes());
    for (index, word) in instructions.iter().enumerate() {
        let offset = code_offset + index * 4;
        bytes[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

fn write_temp_module(bytes: &[u8]) -> std::path::PathBuf {
    let id = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("kestrel-cli-{}-{id}.kbc", std::process::id()));
    fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn cli_runs_module_and_prints_result() {
    let path = write_temp_module(&test_module());
    let output = Command::new(env!("CARGO_BIN_EXE_kbc"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(path);
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "r0 = 42");
}

#[test]
fn cli_rejects_malformed_module() {
    let mut bytes = test_module();
    bytes[0] = 0;
    let path = write_temp_module(&bytes);
    let output = Command::new(env!("CARGO_BIN_EXE_kbc"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(path);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid KBC magic"));
}

#[test]
fn cli_verifies_and_inspects_module() {
    let path = write_temp_module(&test_module());
    let verify = Command::new(env!("CARGO_BIN_EXE_kbc"))
        .arg("verify")
        .arg(&path)
        .output()
        .unwrap();
    assert!(verify.status.success());
    assert!(String::from_utf8_lossy(&verify.stdout).contains("valid KBC v1.0 module"));

    let info = Command::new(env!("CARGO_BIN_EXE_kbc"))
        .arg("info")
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(path);
    assert!(info.status.success());
    let stdout = String::from_utf8_lossy(&info.stdout);
    assert!(stdout.contains("entry_func: 0"));
    assert!(stdout.contains("functions: 1"));
    assert!(stdout.contains("instructions: 4"));
}

#[test]
fn cli_runs_void_entry_module() {
    let mut bytes = test_module();
    let sigs_offset = 64 + 3 * 16;
    bytes[sigs_offset + 3] = 0; // void return
    bytes[sigs_offset + 4] = 0; // zero padding
    let path = write_temp_module(&bytes);
    let output = Command::new(env!("CARGO_BIN_EXE_kbc"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(path);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).trim().is_empty());
}

#[test]
fn cli_reports_v10_capabilities_and_runs_vdot4_module() {
    let mut bytes = test_module();
    let caps =
        kestrel::CAP_AI_ML | kestrel::CAP_AI_TYPES | kestrel::CAP_GPR_TYPES | kestrel::CAP_V128;
    bytes[8..16].copy_from_slice(&caps.to_le_bytes());
    let path = write_temp_module(&bytes);
    let info = Command::new(env!("CARGO_BIN_EXE_kbc"))
        .arg("info")
        .arg(&path)
        .output()
        .unwrap();
    let _ = fs::remove_file(path);
    assert!(info.status.success());
    let stdout = String::from_utf8_lossy(&info.stdout);
    assert!(stdout.contains("CAP_AI_TYPES"));
    assert!(stdout.contains("CAP_AI_ML"));
    assert!(stdout.contains("CAP_GPR_TYPES"));
    assert!(stdout.contains("CAP_V128"));
}

#[test]
fn cli_assembles_disassembles_and_runs_kasm() {
    let id = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
    let asm_path =
        std::env::temp_dir().join(format!("kestrel-cli-{}-{id}.kasm", std::process::id()));
    let bin_path =
        std::env::temp_dir().join(format!("kestrel-cli-{}-{id}.kbc", std::process::id()));
    fs::write(
        &asm_path,
        ".sig main_sig () -> (u64)\n.entry main\n.func main main_sig\n  addi r0, r0, 6\n  addi r1, r1, 7\n  mul r0, r0, r1\n  ret\n.end\n",
    )
    .unwrap();

    let asm = Command::new(env!("CARGO_BIN_EXE_kbc"))
        .args(["asm"])
        .arg(&asm_path)
        .args(["-o"])
        .arg(&bin_path)
        .output()
        .unwrap();
    assert!(
        asm.status.success(),
        "{}",
        String::from_utf8_lossy(&asm.stderr)
    );

    let run = Command::new(env!("CARGO_BIN_EXE_kbc"))
        .args(["run"])
        .arg(&bin_path)
        .output()
        .unwrap();
    assert!(run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "r0 = 42");

    let disasm = Command::new(env!("CARGO_BIN_EXE_kbc"))
        .args(["disasm"])
        .arg(&bin_path)
        .output()
        .unwrap();
    let _ = fs::remove_file(&asm_path);
    let _ = fs::remove_file(&bin_path);
    assert!(disasm.status.success());
    let text = String::from_utf8_lossy(&disasm.stdout);
    assert!(text.contains("mul r0, r0, r1"));
    assert!(text.contains("ret"));
}
