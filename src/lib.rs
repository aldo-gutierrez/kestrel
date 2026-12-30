pub mod aot;
pub(crate) mod aot_x86;
pub(crate) mod aot_x86_avx;
pub(crate) mod aot_x86_sse2;
pub(crate) mod aot_x86_sse41;
pub mod asm;
pub mod disasm;

pub use asm::assemble;
pub use disasm::disassemble;

use std::collections::HashMap;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::thread::ThreadId;

const HEADER_SIZE: usize = 64;
const DIRECTORY_ENTRY_SIZE: usize = 16;
const FUNCTION_RECORD_SIZE: usize = 24;
const TAG_RECORD_SIZE: usize = 12;
const EH_REGION_RECORD_SIZE: usize = 24;
const EH_CLAUSE_RECORD_SIZE: usize = 12;
const MAX_INSTRUCTIONS: u64 = 10_000_000;
const MAX_CALL_DEPTH: usize = 1024;
const MAX_INSTANCE_MEMORY: usize = 256 * 1024 * 1024;
const STACK_SIZE: usize = 1024 * 1024;

const I32_SELECTOR: u8 = 4;
const GPR_F32_SELECTOR: u8 = 12;

pub(crate) fn decode_vector_opcode(opcode: u8) -> Option<(u8, usize)> {
    if opcode == 0x80 {
        return Some((0x80, 32));
    }
    if opcode == 0x81 {
        return Some((0x80, 16));
    }
    if matches!(opcode, 0x82 | 0x84 | 0x86) {
        return Some((opcode, 32));
    }
    if opcode == 0x83 {
        return Some((0x82, 16));
    }
    if opcode == 0x85 {
        return Some((0x84, 16));
    }
    if opcode == 0x87 {
        return Some((0x86, 16));
    }
    let base_opcode = if matches!(opcode, 0xAC..=0xB2 | 0xCC..=0xEF) {
        opcode & 0x7F
    } else {
        opcode
    };
    if matches!(base_opcode, 0x2C..=0x32 | 0x4C..=0x6F) {
        Some((base_opcode, if opcode == base_opcode { 32 } else { 16 }))
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KbcError(pub String);

impl fmt::Display for KbcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug)]
struct CallFrame {
    function_index: usize,
    return_pc: usize,
    registers: [u64; 16],
    vector_registers: [[u8; 32]; 16],
    function_entry_sp: u64,
    max_frame_depth: u64,
}

impl std::error::Error for KbcError {}

#[derive(Debug, Clone)]
struct Function {
    code_word_offset: usize,
    instruction_count: usize,
    signature_index: usize,
    frame_bytes: u32,
    callee_saved_mask: u32,
    flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub calling_convention: u8,
    pub argument_types: Vec<u8>,
    pub return_types: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct GuestRegisters {
    pub gpr: [u64; 16],
    pub vector: [[u8; 32]; 16],
}

#[derive(Debug, Clone)]
struct ExceptionTag {
    signature_index: usize,
    imported: bool,
    name: Option<String>,
}

#[derive(Debug, Clone)]
struct EhRegion {
    function_index: usize,
    start_word: usize,
    end_word: usize,
    parent_index: Option<usize>,
    depth: usize,
    clause_start: usize,
    clause_count: usize,
}

#[derive(Debug, Clone, Copy)]
struct EhClause {
    kind: u32,
    tag_index: u32,
    target_word: usize,
}

#[derive(Debug, Clone)]
struct ExceptionInstance {
    tag_index: usize,
    gpr_payload: [u64; 8],
    vector_payload: [[u8; 32]; 8],
}

pub struct GuestMemory<'a> {
    rodata: &'a [u8],
    globals: &'a mut [u8],
    stack: &'a mut [u8],
    stack_base: u64,
    tls: Option<&'a mut [u8]>,
    tags: &'a [ExceptionTag],
    signatures: &'a [Signature],
    pending_exception: Option<ExceptionInstance>,
}

impl<'a> GuestMemory<'a> {
    pub fn read_bytes(&self, address: u64, len: usize) -> Result<&[u8], KbcError> {
        if let Some(range) = memory_range(
            self.globals.as_ptr() as usize as u64,
            self.globals.len(),
            address,
            len,
        ) {
            return Ok(&self.globals[range]);
        }
        if let Some(range) = memory_range(
            self.rodata.as_ptr() as usize as u64,
            self.rodata.len(),
            address,
            len,
        ) {
            return Ok(&self.rodata[range]);
        }
        if let Some(range) = memory_range(self.stack_base, self.stack.len(), address, len) {
            return Ok(&self.stack[range]);
        }
        if let Some(tls) = &self.tls
            && let Some(range) = memory_range(tls.as_ptr() as usize as u64, tls.len(), address, len)
        {
            return Ok(&tls[range]);
        }
        Err(error("host memory read is outside module memory"))
    }

    pub fn write_bytes(&mut self, address: u64, data: &[u8]) -> Result<(), KbcError> {
        if let Some(range) = memory_range(
            self.globals.as_ptr() as usize as u64,
            self.globals.len(),
            address,
            data.len(),
        ) {
            self.globals[range].copy_from_slice(data);
            return Ok(());
        }
        if let Some(range) = memory_range(self.stack_base, self.stack.len(), address, data.len()) {
            self.stack[range].copy_from_slice(data);
            return Ok(());
        }
        if let Some(tls) = &mut self.tls
            && let Some(range) =
                memory_range(tls.as_ptr() as usize as u64, tls.len(), address, data.len())
        {
            tls[range].copy_from_slice(data);
            return Ok(());
        }
        Err(error("host memory write is outside writable module memory"))
    }

    pub fn read_u64(&self, address: u64) -> Result<u64, KbcError> {
        let bytes = self.read_bytes(address, 8)?;
        Ok(u64::from_le_bytes(bytes.try_into().expect("8-byte slice")))
    }

    pub fn write_u64(&mut self, address: u64, value: u64) -> Result<(), KbcError> {
        self.write_bytes(address, &value.to_le_bytes())
    }

    pub fn throw_imported_tag(
        &mut self,
        name: &str,
        registers: &GuestRegisters,
    ) -> Result<(), KbcError> {
        let (tag_index, tag) = self
            .tags
            .iter()
            .enumerate()
            .find(|(_, tag)| tag.imported && tag.name.as_deref() == Some(name))
            .ok_or_else(|| error(format!("unknown imported exception tag {name}")))?;
        let signature = &self.signatures[tag.signature_index];
        self.pending_exception = Some(capture_exception(
            tag_index,
            signature,
            &registers.gpr,
            &registers.vector,
        ));
        Ok(())
    }
}

pub trait Host {
    fn call_import(
        &mut self,
        name: &str,
        signature: &Signature,
        registers: &mut GuestRegisters,
        memory: &mut GuestMemory<'_>,
    ) -> Result<(), KbcError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuestPtr(pub u64);

pub trait KbcScalar: Sized + 'static {
    const TYPE_CODE: u8;

    fn read_arg(
        registers: &GuestRegisters,
        gpr_index: &mut usize,
        vr_index: &mut usize,
    ) -> Result<Self, KbcError>;

    fn write_return(self, registers: &mut GuestRegisters);
}

macro_rules! impl_gpr_scalar {
    ($ty:ty, $code:expr, $from_u64:expr, $to_u64:expr) => {
        impl KbcScalar for $ty {
            const TYPE_CODE: u8 = $code;

            fn read_arg(
                registers: &GuestRegisters,
                gpr_index: &mut usize,
                _vr_index: &mut usize,
            ) -> Result<Self, KbcError> {
                if *gpr_index >= 8 {
                    return Err(error("host function exceeds GPR register arguments"));
                }
                let raw = registers.gpr[*gpr_index];
                *gpr_index += 1;
                Ok(($from_u64)(raw))
            }

            fn write_return(self, registers: &mut GuestRegisters) {
                registers.gpr[0] = ($to_u64)(self);
            }
        }
    };
}

impl_gpr_scalar!(i8, 0x0, |v| v as i8, |v| v as i64 as u64);
impl_gpr_scalar!(u8, 0x1, |v| v as u8, u64::from);
impl_gpr_scalar!(i16, 0x2, |v| v as i16, |v| v as i64 as u64);
impl_gpr_scalar!(u16, 0x3, |v| v as u16, u64::from);
impl_gpr_scalar!(i32, 0x4, |v| v as i32, |v| v as i64 as u64);
impl_gpr_scalar!(u32, 0x5, |v| v as u32, u64::from);
impl_gpr_scalar!(i64, 0x6, |v| v as i64, |v| v as u64);
impl_gpr_scalar!(u64, 0x7, |v| v, |v| v);
impl_gpr_scalar!(GuestPtr, 0x10, GuestPtr, |v: GuestPtr| v.0);

impl KbcScalar for f32 {
    const TYPE_CODE: u8 = 0x8;

    fn read_arg(
        registers: &GuestRegisters,
        _gpr_index: &mut usize,
        vr_index: &mut usize,
    ) -> Result<Self, KbcError> {
        if *vr_index >= 8 {
            return Err(error("host function exceeds vector register arguments"));
        }
        let bits = u32::from_le_bytes(
            registers.vector[*vr_index][..4]
                .try_into()
                .expect("4-byte f32 lane"),
        );
        *vr_index += 1;
        Ok(f32::from_bits(bits))
    }

    fn write_return(self, registers: &mut GuestRegisters) {
        registers.vector[0][..4].copy_from_slice(&self.to_bits().to_le_bytes());
    }
}

impl KbcScalar for f64 {
    const TYPE_CODE: u8 = 0x9;

    fn read_arg(
        registers: &GuestRegisters,
        _gpr_index: &mut usize,
        vr_index: &mut usize,
    ) -> Result<Self, KbcError> {
        if *vr_index >= 8 {
            return Err(error("host function exceeds vector register arguments"));
        }
        let bits = u64::from_le_bytes(
            registers.vector[*vr_index][..8]
                .try_into()
                .expect("8-byte f64 lane"),
        );
        *vr_index += 1;
        Ok(f64::from_bits(bits))
    }

    fn write_return(self, registers: &mut GuestRegisters) {
        registers.vector[0][..8].copy_from_slice(&self.to_bits().to_le_bytes());
    }
}

pub trait KbcReturn: 'static {
    fn return_types() -> Vec<u8>;
    fn write_return(self, registers: &mut GuestRegisters);
}

impl KbcReturn for () {
    fn return_types() -> Vec<u8> {
        Vec::new()
    }

    fn write_return(self, _registers: &mut GuestRegisters) {}
}

impl<T: KbcScalar> KbcReturn for T {
    fn return_types() -> Vec<u8> {
        vec![T::TYPE_CODE]
    }

    fn write_return(self, registers: &mut GuestRegisters) {
        KbcScalar::write_return(self, registers);
    }
}

type HostHandler =
    Box<dyn FnMut(&Signature, &mut GuestRegisters, &mut GuestMemory<'_>) -> Result<(), KbcError>>;

pub trait IntoHostFunction<Args, Ret>: Sized {
    fn into_handler(self) -> HostHandler;
}

macro_rules! impl_into_host_function {
    ($($arg:ident),*) => {
        impl<$($arg: KbcScalar,)* Ret: KbcReturn, F> IntoHostFunction<($($arg,)*), Ret> for F
        where
            F: FnMut($($arg),*) -> Ret + 'static,
        {
            fn into_handler(mut self) -> HostHandler {
                let expected_args = vec![$($arg::TYPE_CODE),*];
                let expected_returns = Ret::return_types();
                Box::new(move |signature, registers, _memory| {
                    if signature.argument_types != expected_args
                        || signature.return_types != expected_returns
                    {
                        return Err(error(format!(
                            "host import signature mismatch: expected ({expected_args:?}) -> ({expected_returns:?}), got ({:?}) -> ({:?})",
                            signature.argument_types, signature.return_types
                        )));
                    }
                    let mut _gpr_index = 0usize;
                    let mut _vr_index = 0usize;
                    let result = self(
                        $($arg::read_arg(registers, &mut _gpr_index, &mut _vr_index)?),*
                    );
                    result.write_return(registers);
                    Ok(())
                })
            }
        }
    };
}

impl_into_host_function!();
impl_into_host_function!(A0);
impl_into_host_function!(A0, A1);
impl_into_host_function!(A0, A1, A2);
impl_into_host_function!(A0, A1, A2, A3);
impl_into_host_function!(A0, A1, A2, A3, A4);
impl_into_host_function!(A0, A1, A2, A3, A4, A5);
impl_into_host_function!(A0, A1, A2, A3, A4, A5, A6);
impl_into_host_function!(A0, A1, A2, A3, A4, A5, A6, A7);

pub trait IntoCHostFunction<Args, Ret>: Sized {
    fn into_c_handler(self) -> HostHandler;
}

macro_rules! impl_into_c_host_function {
    ($($arg:ident),*) => {
        impl<$($arg: KbcScalar,)* Ret: KbcReturn> IntoCHostFunction<($($arg,)*), Ret>
            for extern "C" fn($($arg),*) -> Ret
        {
            fn into_c_handler(self) -> HostHandler {
                let expected_args = vec![$($arg::TYPE_CODE),*];
                let expected_returns = Ret::return_types();
                Box::new(move |signature, registers, _memory| {
                    if signature.argument_types != expected_args
                        || signature.return_types != expected_returns
                    {
                        return Err(error(format!(
                            "host import signature mismatch: expected ({expected_args:?}) -> ({expected_returns:?}), got ({:?}) -> ({:?})",
                            signature.argument_types, signature.return_types
                        )));
                    }
                    let mut _gpr_index = 0usize;
                    let mut _vr_index = 0usize;
                    let result = self(
                        $($arg::read_arg(registers, &mut _gpr_index, &mut _vr_index)?),*
                    );
                    result.write_return(registers);
                    Ok(())
                })
            }
        }
    };
}

impl_into_c_host_function!();
impl_into_c_host_function!(A0);
impl_into_c_host_function!(A0, A1);
impl_into_c_host_function!(A0, A1, A2);
impl_into_c_host_function!(A0, A1, A2, A3);
impl_into_c_host_function!(A0, A1, A2, A3, A4);
impl_into_c_host_function!(A0, A1, A2, A3, A4, A5);
impl_into_c_host_function!(A0, A1, A2, A3, A4, A5, A6);
impl_into_c_host_function!(A0, A1, A2, A3, A4, A5, A6, A7);

#[derive(Default)]
pub struct HostRegistry {
    handlers: HashMap<String, HostHandler>,
}

impl HostRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_fn<Args, Ret, F>(&mut self, name: impl Into<String>, func: F) -> &mut Self
    where
        F: IntoHostFunction<Args, Ret> + 'static,
    {
        self.handlers.insert(name.into(), func.into_handler());
        self
    }

    pub fn register_c_fn<Args, Ret, F>(&mut self, name: impl Into<String>, func: F) -> &mut Self
    where
        F: IntoCHostFunction<Args, Ret>,
    {
        self.handlers.insert(name.into(), func.into_c_handler());
        self
    }

    pub fn register_raw<F>(&mut self, name: impl Into<String>, handler: F) -> &mut Self
    where
        F: FnMut(&Signature, &mut GuestRegisters, &mut GuestMemory<'_>) -> Result<(), KbcError>
            + 'static,
    {
        self.handlers.insert(name.into(), Box::new(handler));
        self
    }
}

impl Host for HostRegistry {
    fn call_import(
        &mut self,
        name: &str,
        signature: &Signature,
        registers: &mut GuestRegisters,
        memory: &mut GuestMemory<'_>,
    ) -> Result<(), KbcError> {
        let handler = self
            .handlers
            .get_mut(name)
            .ok_or_else(|| error(format!("unresolved host import {name}")))?;
        handler(signature, registers, memory)
    }
}

#[derive(Debug, Clone)]
struct Import {
    name: String,
    signature_index: usize,
}

#[derive(Debug, Clone)]
struct Export {
    name: String,
    function_index: usize,
}

#[derive(Debug)]
struct AlignedBuffer {
    storage: Box<[u8]>,
    offset: usize,
    len: usize,
}

impl AlignedBuffer {
    fn from_slice(bytes: &[u8], alignment: usize) -> Result<Self, KbcError> {
        let allocation_size = bytes
            .len()
            .checked_add(alignment - 1)
            .ok_or_else(|| error("aligned memory allocation size overflows"))?;
        let mut storage = Vec::new();
        storage
            .try_reserve_exact(allocation_size)
            .map_err(|_| error("unable to allocate aligned guest memory"))?;
        storage.resize(allocation_size, 0);
        let storage = storage.into_boxed_slice();
        let storage_base = storage.as_ptr() as usize;
        let aligned_base = storage_base
            .checked_add(alignment - 1)
            .map(|address| address & !(alignment - 1))
            .ok_or_else(|| error("aligned guest memory address overflows"))?;
        let offset = aligned_base - storage_base;
        let mut buffer = Self {
            storage,
            offset,
            len: bytes.len(),
        };
        buffer.deref_mut().copy_from_slice(bytes);
        Ok(buffer)
    }

    fn zeroed(len: usize, alignment: usize) -> Result<Self, KbcError> {
        let allocation_size = len
            .checked_add(alignment - 1)
            .ok_or_else(|| error("aligned memory allocation size overflows"))?;
        let mut storage = Vec::new();
        storage
            .try_reserve_exact(allocation_size)
            .map_err(|_| error("unable to allocate aligned guest memory"))?;
        storage.resize(allocation_size, 0);
        let storage = storage.into_boxed_slice();
        let storage_base = storage.as_ptr() as usize;
        let aligned_base = storage_base
            .checked_add(alignment - 1)
            .map(|address| address & !(alignment - 1))
            .ok_or_else(|| error("aligned guest memory address overflows"))?;
        Ok(Self {
            storage,
            offset: aligned_base - storage_base,
            len,
        })
    }

    fn address(&self) -> u64 {
        self.as_ptr() as usize as u64
    }
}

impl Deref for AlignedBuffer {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        &self.storage[self.offset..self.offset + self.len]
    }
}

impl DerefMut for AlignedBuffer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.storage[self.offset..self.offset + self.len]
    }
}

#[derive(Debug)]
pub struct Module {
    has_relocations: bool,
    entry_func: Option<usize>,
    functions: Vec<Function>,
    signatures: Vec<Signature>,
    imports: Vec<Import>,
    exports: Vec<Export>,
    tags: Vec<ExceptionTag>,
    eh_regions: Vec<EhRegion>,
    eh_clauses: Vec<EhClause>,
    code: Vec<u32>,
    rodata: AlignedBuffer,
    globals: AlignedBuffer,
    tls_template: AlignedBuffer,
    tls_blocks: HashMap<ThreadId, AlignedBuffer>,
    live_exceptions: HashMap<u64, ExceptionInstance>,
    next_exn_handle: u64,
    stack: AlignedBuffer,
    stack_base: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutionResult {
    pub r0: u64,
}

impl Module {
    pub fn version(&self) -> (u16, u16) {
        (1, 0)
    }

    pub fn entry_func(&self) -> Option<usize> {
        self.entry_func
    }

    pub fn entry_signature(&self) -> Option<&Signature> {
        self.entry_func
            .map(|index| &self.signatures[self.functions[index].signature_index])
    }

    pub fn function_count(&self) -> usize {
        self.functions.len()
    }

    pub fn instruction_count(&self) -> usize {
        self.code.len()
    }

    pub fn rodata_len(&self) -> usize {
        self.rodata.len()
    }

    pub fn global_len(&self) -> usize {
        self.globals.len()
    }

    pub fn tls_len(&self) -> usize {
        self.tls_template.len()
    }

    pub fn tag_count(&self) -> usize {
        self.tags.len()
    }

    pub fn eh_region_count(&self) -> usize {
        self.eh_regions.len()
    }

    pub fn live_exception_count(&self) -> usize {
        self.live_exceptions.len()
    }

    pub fn drop_current_thread_tls(&mut self) {
        self.tls_blocks.remove(&std::thread::current().id());
    }

    pub fn imports(&self) -> impl Iterator<Item = &str> {
        self.imports.iter().map(|import| import.name.as_str())
    }

    pub fn exports(&self) -> impl Iterator<Item = (&str, usize)> {
        self.exports
            .iter()
            .map(|export| (export.name.as_str(), export.function_index))
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, KbcError> {
        if bytes.len() < HEADER_SIZE {
            return Err(error("file is shorter than the 64-byte KBC header"));
        }
        if &bytes[0..4] != b"KBC\0" {
            return Err(error("invalid KBC magic"));
        }
        let version_major = read_u16(bytes, 4)?;
        let version_minor = read_u16(bytes, 6)?;
        if version_major != 1 || version_minor != 0 {
            return Err(error("only KBC version 1.0 is supported"));
        }

        let section_count = read_u32(bytes, 24)? as usize;
        let raw_entry_func = read_u32(bytes, 28)?;
        let entry_func = if raw_entry_func == u32::MAX {
            None
        } else {
            Some(raw_entry_func as usize)
        };
        let file_size = read_u32(bytes, 32)? as usize;
        let checksum = read_u32(bytes, 36)?;
        if file_size != bytes.len() {
            return Err(error("header file_size does not match the input length"));
        }
        if bytes[8..24].iter().any(|byte| *byte != 0) || bytes[40..64].iter().any(|byte| *byte != 0)
        {
            return Err(error("reserved header bytes must be zero"));
        }
        if checksum != 0 && crc32c(&bytes[40..]) != checksum {
            return Err(error("CRC32C checksum mismatch"));
        }

        let directory_size = section_count
            .checked_mul(DIRECTORY_ENTRY_SIZE)
            .and_then(|size| HEADER_SIZE.checked_add(size))
            .ok_or_else(|| error("section directory size overflows"))?;
        if directory_size > bytes.len() {
            return Err(error("section directory extends beyond the file"));
        }

        let mut sections = [None; 16];
        let mut ranges = Vec::new();
        for index in 0..section_count {
            let entry = HEADER_SIZE + index * DIRECTORY_ENTRY_SIZE;
            let kind = read_u32(bytes, entry)? as usize;
            let flags = read_u32(bytes, entry + 4)?;
            let offset = read_u32(bytes, entry + 8)? as usize;
            let size = read_u32(bytes, entry + 12)? as usize;
            if kind >= sections.len() || kind == 0 {
                return Err(error(format!("unknown section type {kind}")));
            }
            if flags != 0 && !(kind == 11 && flags == 1) {
                return Err(error(format!(
                    "section {kind} uses unsupported flags 0x{flags:X}"
                )));
            }
            if sections[kind].is_some() {
                return Err(error(format!("duplicate section type {kind}")));
            }

            if kind == 3 || kind == 13 {
                if offset != 0 {
                    return Err(error(format!(
                        "runtime-zeroed section {kind} must have file offset zero"
                    )));
                }
            } else {
                let end = offset
                    .checked_add(size)
                    .ok_or_else(|| error("section bounds overflow"))?;
                if offset < directory_size || end > bytes.len() {
                    return Err(error(format!(
                        "section {kind} is outside the section-data area"
                    )));
                }
                let alignment = section_alignment(kind);
                if !offset.is_multiple_of(alignment) {
                    return Err(error(format!(
                        "section {kind} offset is not aligned to {alignment} bytes"
                    )));
                }
                if size != 0 {
                    ranges.push((offset, end, kind));
                }
            }
            sections[kind] = Some((offset, size));
        }

        ranges.sort_unstable_by_key(|range| range.0);
        for pair in ranges.windows(2) {
            if pair[0].1 > pair[1].0 {
                return Err(error(format!(
                    "sections {} and {} overlap",
                    pair[0].2, pair[1].2
                )));
            }
        }

        let rodata = optional_section_slice(bytes, &sections, 1)?;
        let data = optional_section_slice(bytes, &sections, 2)?;
        let bss_size = sections[3].map_or(0, |(_, size)| size);
        let global_size = data
            .len()
            .checked_add(bss_size)
            .ok_or_else(|| error("global memory size overflows"))?;
        if global_size > MAX_INSTANCE_MEMORY {
            return Err(error(format!(
                "global memory exceeds the interpreter limit of {MAX_INSTANCE_MEMORY} bytes"
            )));
        }
        let mut globals = Vec::new();
        globals
            .try_reserve_exact(global_size)
            .map_err(|_| error("unable to allocate module global memory"))?;
        globals.extend_from_slice(data);
        globals.resize(global_size, 0);

        let tdata = optional_section_slice(bytes, &sections, 12)?;
        let tbss_size = sections[13].map_or(0, |(_, size)| size);
        let tls_size = tdata
            .len()
            .checked_add(tbss_size)
            .ok_or_else(|| error("TLS memory size overflows"))?;
        if tls_size > MAX_INSTANCE_MEMORY {
            return Err(error(format!(
                "TLS memory exceeds the interpreter limit of {MAX_INSTANCE_MEMORY} bytes"
            )));
        }
        let mut tls_template_vec = Vec::new();
        tls_template_vec
            .try_reserve_exact(tls_size)
            .map_err(|_| error("unable to allocate module TLS template"))?;
        tls_template_vec.extend_from_slice(tdata);
        tls_template_vec.resize(tls_size, 0);

        let sigs = section_slice(bytes, &sections, 5, "sigs")?;
        let signatures = validate_signatures(sigs)?;
        let strings = optional_section_slice(bytes, &sections, 10)?;
        let imports = parse_imports(
            optional_section_slice(bytes, &sections, 6)?,
            strings,
            &signatures,
        )?;
        let tags = parse_tags(
            optional_section_slice(bytes, &sections, 14)?,
            strings,
            &signatures,
        )?;
        let funcs_bytes = section_slice(bytes, &sections, 8, "funcs")?;
        let code_bytes = section_slice(bytes, &sections, 9, "code")?;
        if funcs_bytes.is_empty() || funcs_bytes.len() % FUNCTION_RECORD_SIZE != 0 {
            return Err(error(".funcs must contain complete 24-byte records"));
        }
        if code_bytes.is_empty() || code_bytes.len() % 4 != 0 {
            return Err(error(".code must contain complete 32-bit instructions"));
        }

        let functions = parse_functions(funcs_bytes, code_bytes.len() / 4, &signatures)?;
        let (eh_regions, eh_clauses) = match sections[15] {
            Some((offset, size)) => parse_eh(
                bytes
                    .get(offset..offset + size)
                    .ok_or_else(|| error(".eh section is out of bounds"))?,
                &functions,
                &tags,
            )?,
            None => (Vec::new(), Vec::new()),
        };
        let exports = parse_exports(
            optional_section_slice(bytes, &sections, 7)?,
            strings,
            &functions,
            &signatures,
        )?;
        if let Some(entry_func) = entry_func {
            if entry_func >= functions.len() {
                return Err(error(".entry_func does not name a function"));
            }
            let entry_signature = &signatures[functions[entry_func].signature_index];
            if entry_signature.calling_convention == 1 {
                validate_ffi_signature(entry_signature)?;
            } else {
                validate_internal_signature(entry_signature, entry_func, 0)?;
            }
        }
        let code = code_bytes
            .chunks_exact(4)
            .map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
            .collect::<Vec<_>>();

        verify_code(
            &code,
            &functions,
            &signatures,
            rodata,
            global_size,
            tls_size,
            imports.len(),
            tags.len(),
        )?;

        let mut owned_rodata = AlignedBuffer::from_slice(rodata, 32)?;
        let mut globals = AlignedBuffer::from_slice(&globals, 32)?;
        let mut tls_template = AlignedBuffer::from_slice(&tls_template_vec, 32)?;
        let stack = AlignedBuffer::zeroed(STACK_SIZE, 32)?;
        let stack_base = stack.address();
        apply_relocations(
            optional_section_slice(bytes, &sections, 4)?,
            &mut owned_rodata,
            &mut globals,
            &mut tls_template,
            data.len(),
            bss_size,
            tdata.len(),
            functions.len(),
        )?;

        Ok(Self {
            has_relocations: sections[4].is_some_and(|(_, size)| size != 0),
            entry_func,
            functions,
            signatures,
            imports,
            exports,
            tags,
            eh_regions,
            eh_clauses,
            code,
            rodata: owned_rodata,
            globals,
            tls_template,
            tls_blocks: HashMap::new(),
            live_exceptions: HashMap::new(),
            next_exn_handle: 1,
            stack,
            stack_base,
        })
    }

    pub fn run(&mut self) -> Result<ExecutionResult, KbcError> {
        self.run_simple(None)
    }

    pub fn run_with_host(&mut self, host: &mut dyn Host) -> Result<ExecutionResult, KbcError> {
        self.run_simple(Some(host))
    }

    pub fn run_with_registers(
        &mut self,
        registers: GuestRegisters,
    ) -> Result<GuestRegisters, KbcError> {
        let entry_func = self
            .entry_func
            .ok_or_else(|| error("library module has no entry function"))?;
        self.run_internal(entry_func, registers, None)
    }

    pub fn run_with_registers_and_host(
        &mut self,
        registers: GuestRegisters,
        host: &mut dyn Host,
    ) -> Result<GuestRegisters, KbcError> {
        let entry_func = self
            .entry_func
            .ok_or_else(|| error("library module has no entry function"))?;
        self.run_internal(entry_func, registers, Some(host))
    }

    fn run_simple(&mut self, host: Option<&mut dyn Host>) -> Result<ExecutionResult, KbcError> {
        let entry_func = self
            .entry_func
            .ok_or_else(|| error("library module has no entry function"))?;
        let entry_signature = &self.signatures[self.functions[entry_func].signature_index];
        if !entry_signature.argument_types.is_empty() {
            return Err(error(
                "entry function requires arguments; use run_with_registers",
            ));
        }
        let returns_r0 = match entry_signature.return_types.as_slice() {
            [] => false,
            [ty] if matches!(*ty, 0..=7 | 0x10 | 0x14) => true,
            _ => {
                return Err(error(
                    "entry function return signature requires run_with_registers",
                ));
            }
        };
        let result = self.run_internal(entry_func, GuestRegisters::default(), host)?;
        Ok(ExecutionResult {
            r0: if returns_r0 { result.gpr[0] } else { 0 },
        })
    }

    pub fn call_export(
        &mut self,
        name: &str,
        registers: GuestRegisters,
    ) -> Result<GuestRegisters, KbcError> {
        let function_index = self
            .exports
            .iter()
            .find(|export| export.name == name)
            .map(|export| export.function_index)
            .ok_or_else(|| error(format!("unknown export {name}")))?;
        self.run_internal(function_index, registers, None)
    }

    pub fn call_export_with_host(
        &mut self,
        name: &str,
        registers: GuestRegisters,
        host: &mut dyn Host,
    ) -> Result<GuestRegisters, KbcError> {
        let function_index = self
            .exports
            .iter()
            .find(|export| export.name == name)
            .map(|export| export.function_index)
            .ok_or_else(|| error(format!("unknown export {name}")))?;
        self.run_internal(function_index, registers, Some(host))
    }

    fn run_internal(
        &mut self,
        entry_function: usize,
        registers: GuestRegisters,
        mut host: Option<&mut dyn Host>,
    ) -> Result<GuestRegisters, KbcError> {
        let mut function_index = entry_function;
        let mut call_stack = Vec::new();
        let mut regs = registers.gpr;
        regs[15] = self.stack_base + STACK_SIZE as u64;
        let mut vr = registers.vector;
        let entry_signature = &self.signatures[self.functions[entry_function].signature_index];
        normalize_vector_signature(&entry_signature.argument_types, &mut vr, 8);
        let mut function_entry_sp = regs[15];
        let mut max_frame_depth = 0u64;
        let mut pc = 0usize;
        let mut steps = 0u64;
        loop {
            if steps >= MAX_INSTRUCTIONS {
                return Err(error("instruction limit exceeded"));
            }
            steps += 1;
            let function = &self.functions[function_index];
            let word = self.code[function.code_word_offset + pc];
            let raw_opcode = (word >> 24) as u8;
            let (opcode, vector_bytes) =
                decode_vector_opcode(raw_opcode).unwrap_or((raw_opcode, 32));
            let next_pc = pc + 1;
            match opcode {
                0x00 => pc = next_pc,
                0x01 => {
                    let trap_code = word & 0x000F_FFFF;
                    return Err(error(format!("KBC trap {trap_code}")));
                }
                0x02 => pc = branch_target(pc, sign_extend(word & 0x00FF_FFFF, 24))?,
                0x03 => {
                    let ra = ((word >> 20) & 0xF) as usize;
                    let rb = ((word >> 16) & 0xF) as usize;
                    let condition = (word & 0xF) as u8;
                    if compare_int(regs[ra], regs[rb], condition)? {
                        let offset = sign_extend((word >> 4) & 0xFFF, 12);
                        pc = branch_target(pc, offset)?;
                    } else {
                        pc = next_pc;
                    }
                }
                0x04 | 0x05 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let should_branch = (regs[rd] == 0) == (opcode == 0x04);
                    if should_branch {
                        pc = branch_target(pc, sign_extend(word & 0x000F_FFFF, 20))?;
                    } else {
                        pc = next_pc;
                    }
                }
                0x06 => {
                    let ra = ((word >> 20) & 0xF) as usize;
                    let rb = ((word >> 16) & 0xF) as usize;
                    let condition = (word & 0x7) as u8;
                    let type4 = if word & 0x8 == 0 { 8 } else { 9 };
                    if compare_fp(&vr, &regs, ra, rb, type4, condition)? {
                        pc = branch_target(pc, sign_extend((word >> 4) & 0xFFF, 12))?;
                    } else {
                        pc = next_pc;
                    }
                }
                0x07 => {
                    if !regs[15].is_multiple_of(32) {
                        return Err(error("stack pointer is not 32-byte aligned at call"));
                    }
                    let target = (word & 0x00FF_FFFF) as usize;
                    let target_signature = &self.signatures[self.functions[target].signature_index];
                    normalize_vector_signature(&target_signature.argument_types, &mut vr, 8);
                    if call_stack.len() >= MAX_CALL_DEPTH {
                        return Err(error("call stack limit exceeded"));
                    }
                    call_stack.push(CallFrame {
                        function_index,
                        return_pc: next_pc,
                        registers: regs,
                        vector_registers: vr,
                        function_entry_sp,
                        max_frame_depth,
                    });
                    let mut callee_registers = [0u64; 16];
                    callee_registers[..8].copy_from_slice(&regs[..8]);
                    callee_registers[10..14].copy_from_slice(&regs[10..14]);
                    callee_registers[15] = regs[15];
                    regs = callee_registers;
                    function_index = target;
                    function_entry_sp = regs[15];
                    max_frame_depth = 0;
                    pc = 0;
                }
                0x08 => {
                    if !regs[15].is_multiple_of(32) {
                        return Err(error("stack pointer is not 32-byte aligned at call.ind"));
                    }
                    if call_stack.len() >= MAX_CALL_DEPTH {
                        return Err(error("call stack limit exceeded"));
                    }
                    let target = usize::try_from(regs[((word >> 16) & 0xF) as usize])
                        .map_err(|_| error("indirect call target is out of bounds"))?;
                    if target >= self.functions.len() {
                        return Err(error("indirect call target is out of bounds"));
                    }
                    let target_function = &self.functions[target];
                    let target_signature = &self.signatures[target_function.signature_index];
                    validate_callable_signature(target_signature, false, function_index, pc)?;
                    normalize_vector_signature(&target_signature.argument_types, &mut vr, 8);
                    if ((word >> 20) & 0xF) == 1 {
                        let expected_index = (word & 0xFFFF) as usize;
                        if target_function.signature_index != expected_index
                            && target_signature != &self.signatures[expected_index]
                        {
                            return Err(error("indirect call signature mismatch"));
                        }
                    }
                    call_stack.push(CallFrame {
                        function_index,
                        return_pc: next_pc,
                        registers: regs,
                        vector_registers: vr,
                        function_entry_sp,
                        max_frame_depth,
                    });
                    let mut callee_registers = [0u64; 16];
                    callee_registers[..8].copy_from_slice(&regs[..8]);
                    callee_registers[10..14].copy_from_slice(&regs[10..14]);
                    callee_registers[15] = regs[15];
                    regs = callee_registers;
                    function_index = target;
                    function_entry_sp = regs[15];
                    max_frame_depth = 0;
                    pc = 0;
                }
                0x09 => {
                    if !regs[15].is_multiple_of(32) {
                        return Err(error("stack pointer is not 32-byte aligned at call.ffi"));
                    }
                    let import_index = (word & 0x00FF_FFFF) as usize;
                    let import = self
                        .imports
                        .get(import_index)
                        .ok_or_else(|| error("foreign import index is out of bounds"))?;
                    let signature = &self.signatures[import.signature_index];
                    let handler = host.as_deref_mut().ok_or_else(|| {
                        error(format!("host is required for import {}", import.name))
                    })?;
                    let saved_gpr = [regs[10], regs[11], regs[12], regs[13], regs[15]];
                    let saved_vector = [vr[10], vr[11], vr[12], vr[13]];
                    let mut guest_registers = GuestRegisters {
                        gpr: regs,
                        vector: vr,
                    };
                    let current_thread = std::thread::current().id();
                    let tls_slice = self
                        .tls_blocks
                        .get_mut(&current_thread)
                        .map(|buffer| &mut buffer[..]);
                    let mut guest_memory = GuestMemory {
                        rodata: &self.rodata,
                        globals: &mut self.globals,
                        stack: &mut self.stack,
                        stack_base: self.stack_base,
                        tls: tls_slice,
                        tags: &self.tags,
                        signatures: &self.signatures,
                        pending_exception: None,
                    };
                    handler.call_import(
                        &import.name,
                        signature,
                        &mut guest_registers,
                        &mut guest_memory,
                    )?;
                    let pending_exception = guest_memory.pending_exception.take();
                    regs = guest_registers.gpr;
                    vr = guest_registers.vector;
                    regs[10..14].copy_from_slice(&saved_gpr[..4]);
                    regs[15] = saved_gpr[4];
                    vr[10..14].copy_from_slice(&saved_vector);
                    if let Some(exception) = pending_exception {
                        self.unwind_exception(
                            exception,
                            &mut function_index,
                            &mut pc,
                            &mut call_stack,
                            &mut regs,
                            &mut vr,
                            &mut function_entry_sp,
                            &mut max_frame_depth,
                        )?;
                    } else {
                        pc = next_pc;
                    }
                }
                0x0B => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let condition = (word & 0xF) as u8;
                    let matched = if ((word >> 8) & 0xF) as u8 == I32_SELECTOR {
                        compare_int_i32(regs[ra], regs[rb], condition)?
                    } else {
                        compare_int(regs[ra], regs[rb], condition)?
                    };
                    regs[rd] = u64::from(matched);
                    pc = next_pc;
                }
                0x0C => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let rc = ((word >> 8) & 0xF) as usize;
                    regs[rd] = if regs[rc] != 0 { regs[ra] } else { regs[rb] };
                    pc = next_pc;
                }
                0x76 => {
                    let ra = ((word >> 20) & 0xF) as usize;
                    let rb = ((word >> 16) & 0xF) as usize;
                    let trap_code = (word >> 4) & 0xFFF;
                    if compare_int(regs[ra], regs[rb], (word & 0xF) as u8)? {
                        return Err(error(format!("KBC trap {trap_code}")));
                    }
                    pc = next_pc;
                }
                0x0D => {
                    let index_register = ((word >> 20) & 0xF) as usize;
                    let table_offset = (word & 0x000F_FFFF) as usize;
                    let count = read_u32(&self.rodata, table_offset)? as u64;
                    let target_offset = if regs[index_register] < count {
                        table_offset + 8 + regs[index_register] as usize * 4
                    } else {
                        table_offset + 4
                    };
                    pc = read_u32(&self.rodata, target_offset)? as usize;
                }
                0x0A => {
                    if regs[15] != function_entry_sp {
                        return Err(error("function returned with an unbalanced stack pointer"));
                    }
                    normalize_vector_signature(
                        &self.signatures[function.signature_index].return_types,
                        &mut vr,
                        2,
                    );
                    if let Some(frame) = call_stack.pop() {
                        let return_values = [regs[0], regs[1]];
                        let vector_return_values = [vr[0], vr[1]];
                        let callee_saved_mask = function.callee_saved_mask;
                        for register in 10..=13 {
                            if callee_saved_mask & (1 << register) != 0 {
                                regs[register] = frame.registers[register];
                            }
                            if callee_saved_mask & (1 << (register + 16)) != 0 {
                                vr[register] = frame.vector_registers[register];
                            }
                        }
                        regs[15] = frame.registers[15];
                        regs[0] = return_values[0];
                        regs[1] = return_values[1];
                        vr[0] = vector_return_values[0];
                        vr[1] = vector_return_values[1];
                        function_index = frame.function_index;
                        function_entry_sp = frame.function_entry_sp;
                        max_frame_depth = frame.max_frame_depth;
                        pc = frame.return_pc;
                    } else {
                        return Ok(GuestRegisters {
                            gpr: regs,
                            vector: vr,
                        });
                    }
                }
                0x0E => {
                    if !function_entry_sp.is_multiple_of(32) {
                        return Err(error("stack pointer is not 32-byte aligned at call.tail"));
                    }
                    let target = (word & 0x00FF_FFFF) as usize;
                    let target_signature = &self.signatures[self.functions[target].signature_index];
                    normalize_vector_signature(&target_signature.argument_types, &mut vr, 8);
                    restore_tail_callee_saved(
                        &mut regs,
                        &mut vr,
                        &call_stack,
                        function.callee_saved_mask,
                    );
                    regs[15] = function_entry_sp;
                    let mut callee_registers = [0u64; 16];
                    callee_registers[..8].copy_from_slice(&regs[..8]);
                    callee_registers[10..14].copy_from_slice(&regs[10..14]);
                    callee_registers[15] = regs[15];
                    regs = callee_registers;
                    function_index = target;
                    function_entry_sp = regs[15];
                    max_frame_depth = 0;
                    pc = 0;
                }
                0x0F => {
                    if !function_entry_sp.is_multiple_of(32) {
                        return Err(error(
                            "stack pointer is not 32-byte aligned at call.ind.tail",
                        ));
                    }
                    let target = usize::try_from(regs[((word >> 16) & 0xF) as usize])
                        .map_err(|_| error("indirect tail-call target is out of bounds"))?;
                    let target_function = self
                        .functions
                        .get(target)
                        .ok_or_else(|| error("indirect tail-call target is out of bounds"))?;
                    let caller_signature =
                        &self.signatures[self.functions[function_index].signature_index];
                    let target_signature = &self.signatures[target_function.signature_index];
                    validate_callable_signature(target_signature, true, function_index, pc)?;
                    normalize_vector_signature(&target_signature.argument_types, &mut vr, 8);
                    if caller_signature.return_types != target_signature.return_types {
                        return Err(error("indirect tail-call return signature mismatch"));
                    }
                    if ((word >> 20) & 0xF) == 1 {
                        let expected_index = (word & 0xFFFF) as usize;
                        if target_function.signature_index != expected_index
                            && target_signature != &self.signatures[expected_index]
                        {
                            return Err(error("indirect tail-call signature mismatch"));
                        }
                    }
                    restore_tail_callee_saved(
                        &mut regs,
                        &mut vr,
                        &call_stack,
                        function.callee_saved_mask,
                    );
                    regs[15] = function_entry_sp;
                    let mut callee_registers = [0u64; 16];
                    callee_registers[..8].copy_from_slice(&regs[..8]);
                    callee_registers[10..14].copy_from_slice(&regs[10..14]);
                    callee_registers[15] = regs[15];
                    regs = callee_registers;
                    function_index = target;
                    function_entry_sp = regs[15];
                    max_frame_depth = 0;
                    pc = 0;
                }
                0x10 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    regs[rd] = regs[ra];
                    pc = next_pc;
                }
                0x11 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let imm = sign_extend((word >> 4) & 0xFFF, 12) as u64;
                    if rd == 15 {
                        let new_sp = checked_address(regs[ra], imm as i64)?;
                        let depth = function_entry_sp
                            .checked_sub(new_sp)
                            .ok_or_else(|| error("stack pointer moved above its frame"))?;
                        if new_sp < self.stack_base
                            || new_sp > self.stack_base + STACK_SIZE as u64
                            || depth > function.frame_bytes as u64
                        {
                            return Err(error("stack overflow or frame exceeds .funcs metadata"));
                        }
                        max_frame_depth = max_frame_depth.max(depth);
                        regs[15] = new_sp;
                    } else if (word & 0xF) as u8 == I32_SELECTOR {
                        regs[rd] = u64::from((regs[ra] as u32).wrapping_add(imm as u32));
                    } else {
                        regs[rd] = regs[ra].wrapping_add(imm);
                    }
                    pc = next_pc;
                }
                0x12..=0x16 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let a = regs[ra] as u32;
                    let b = regs[rb] as u32;
                    regs[rd] = if ((word >> 8) & 0xF) as u8 == I32_SELECTOR {
                        match opcode {
                            0x12 => u64::from(a.wrapping_add(b)),
                            0x13 => u64::from(a.wrapping_sub(b)),
                            0x14 => u64::from(a.wrapping_mul(b)),
                            0x15 => (((a as i32 as i64) * (b as i32 as i64)) >> 32) as u32 as u64,
                            0x16 => ((u64::from(a) * u64::from(b)) >> 32) as u64,
                            _ => unreachable!(),
                        }
                    } else {
                        match opcode {
                            0x12 => regs[ra].wrapping_add(regs[rb]),
                            0x13 => regs[ra].wrapping_sub(regs[rb]),
                            0x14 => regs[ra].wrapping_mul(regs[rb]),
                            0x15 => {
                                (((regs[ra] as i64 as i128) * (regs[rb] as i64 as i128)) >> 64)
                                    as u64
                            }
                            0x16 => ((regs[ra] as u128 * regs[rb] as u128) >> 64) as u64,
                            _ => unreachable!(),
                        }
                    };
                    pc = next_pc;
                }
                0x17..=0x1A => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let i32_mode = ((word >> 8) & 0xF) as u8 == I32_SELECTOR;
                    let a32 = regs[ra] as u32;
                    let b32 = regs[rb] as u32;
                    if if i32_mode { b32 == 0 } else { regs[rb] == 0 } {
                        return Err(error("integer division by zero"));
                    }
                    regs[rd] = if i32_mode {
                        match opcode {
                            0x17 => (a32 as i32)
                                .checked_div(b32 as i32)
                                .ok_or_else(|| error("signed integer division overflow"))?
                                as u32 as u64,
                            0x18 => u64::from(a32 / b32),
                            0x19 if a32 as i32 == i32::MIN && b32 as i32 == -1 => 0,
                            0x19 => ((a32 as i32) % (b32 as i32)) as u32 as u64,
                            0x1A => u64::from(a32 % b32),
                            _ => unreachable!(),
                        }
                    } else {
                        match opcode {
                            0x17 => (regs[ra] as i64)
                                .checked_div(regs[rb] as i64)
                                .ok_or_else(|| error("signed integer division overflow"))?
                                as u64,
                            0x18 => regs[ra] / regs[rb],
                            0x19 => (regs[ra] as i64)
                                .checked_rem(regs[rb] as i64)
                                .ok_or_else(|| error("signed integer remainder overflow"))?
                                as u64,
                            0x1A => regs[ra] % regs[rb],
                            _ => unreachable!(),
                        }
                    };
                    pc = next_pc;
                }
                0x1B..=0x1D => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let (a, b) = if ((word >> 8) & 0xF) as u8 == I32_SELECTOR {
                        (u64::from(regs[ra] as u32), u64::from(regs[rb] as u32))
                    } else {
                        (regs[ra], regs[rb])
                    };
                    regs[rd] = match opcode {
                        0x1B => a & b,
                        0x1C => a | b,
                        0x1D => a ^ b,
                        _ => unreachable!(),
                    };
                    pc = next_pc;
                }
                0x1E => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    regs[rd] = if ((word >> 8) & 0xF) as u8 == I32_SELECTOR {
                        u64::from(!(regs[ra] as u32))
                    } else {
                        !regs[ra]
                    };
                    pc = next_pc;
                }
                0x1F..=0x21 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let i32_mode = ((word >> 8) & 0xF) as u8 == I32_SELECTOR;
                    if i32_mode {
                        let count = (regs[rb] as u32) & 31;
                        let value = regs[ra] as u32;
                        regs[rd] = match opcode {
                            0x1F => u64::from(value << count),
                            0x20 => u64::from(value >> count),
                            0x21 => ((value as i32) >> count) as u32 as u64,
                            _ => unreachable!(),
                        };
                    } else {
                        let count = (regs[rb] & 63) as u32;
                        regs[rd] = match opcode {
                            0x1F => regs[ra] << count,
                            0x20 => regs[ra] >> count,
                            0x21 => ((regs[ra] as i64) >> count) as u64,
                            _ => unreachable!(),
                        };
                    }
                    pc = next_pc;
                }
                0x22..=0x24 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let imm = (word >> 4) & 0xFFF;
                    let type4 = (word & 0xF) as u8;
                    regs[rd] = match (opcode, type4) {
                        (0x22, 0) => regs[ra] << (imm & 63),
                        (0x22, I32_SELECTOR) => u64::from((regs[ra] as u32) << (imm & 31)),
                        (0x23, 0) => regs[ra] >> (imm & 63),
                        (0x23, 1) => ((regs[ra] as i64) >> (imm & 63)) as u64,
                        (0x23, 4) => u64::from((regs[ra] as u32) >> (imm & 31)),
                        (0x23, 5) => (((regs[ra] as u32 as i32) >> (imm & 31)) as u32) as u64,
                        (0x24, 0) => regs[ra] & sign_extend(imm, 12) as u64,
                        (0x24, 1) => regs[ra] | sign_extend(imm, 12) as u64,
                        (0x24, 2) => regs[ra] ^ sign_extend(imm, 12) as u64,
                        (0x24, 4) => u64::from((regs[ra] as u32) & (sign_extend(imm, 12) as u32)),
                        (0x24, 5) => u64::from((regs[ra] as u32) | (sign_extend(imm, 12) as u32)),
                        (0x24, 6) => u64::from((regs[ra] as u32) ^ (sign_extend(imm, 12) as u32)),
                        _ => unreachable!(),
                    };
                    pc = next_pc;
                }
                0x25 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    regs[rd] = if ((word >> 8) & 0xF) as u8 == I32_SELECTOR {
                        let value = regs[ra] as u32;
                        match word & 0xFF {
                            0 => u64::from(value.leading_zeros()),
                            1 => u64::from(value.trailing_zeros()),
                            2 => u64::from(value.count_ones()),
                            _ => unreachable!(),
                        }
                    } else {
                        match word & 0xFF {
                            0 => u64::from(regs[ra].leading_zeros()),
                            1 => u64::from(regs[ra].trailing_zeros()),
                            2 => u64::from(regs[ra].count_ones()),
                            _ => unreachable!(),
                        }
                    };
                    pc = next_pc;
                }
                0x26 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    let sign = (word & 1) == 0;
                    let width = match type4 {
                        0 | 1 => 8,
                        2 | 3 => 16,
                        4 | 5 => 32,
                        _ => unreachable!(),
                    };
                    let mask = (1u64 << width) - 1;
                    let value = regs[ra] & mask;
                    regs[rd] = if sign {
                        ((value << (64 - width)) as i64 >> (64 - width)) as u64
                    } else {
                        value
                    };
                    pc = next_pc;
                }
                0x27 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    let width = bitcast_width(type4)?;
                    if word & 1 == 0 {
                        vr[rd][..width].copy_from_slice(&regs[ra].to_le_bytes()[..width]);
                    } else {
                        regs[rd] = u64::from_le_bytes({
                            let mut bytes = [0; 8];
                            bytes[..width].copy_from_slice(&vr[ra][..width]);
                            bytes
                        });
                    }
                    pc = next_pc;
                }
                0x28 | 0x29 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let displacement = sign_extend((word >> 4) & 0xFFF, 12);
                    let address = checked_address(regs[ra], displacement)?;
                    let (width, signed) = scalar_memory_type((word & 0xF) as u8)?;
                    if opcode == 0x28 {
                        regs[rd] = self.load_scalar(address, width, signed)?;
                    } else {
                        self.store_scalar(address, width, regs[rd])?;
                    }
                    pc = next_pc;
                }
                0x2A => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let offset = (word & 0x000F_FFFF) as usize;
                    regs[rd] = u64::from_le_bytes(
                        self.rodata[offset..offset + 8]
                            .try_into()
                            .expect("verified 8-byte constant"),
                    );
                    pc = next_pc;
                }
                0x2B => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    regs[rd] = checked_address(regs[ra], sign_extend((word >> 4) & 0xFFF, 12))?;
                    pc = next_pc;
                }
                0x2C..=0x2F => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let displacement = sign_extend((word >> 4) & 0xFFF, 12);
                    let address = checked_address(regs[ra], displacement)?;
                    if opcode == 0x2C || opcode == 0x2D {
                        if opcode == 0x2D && !address.is_multiple_of(vector_bytes as u64) {
                            return Err(error(if vector_bytes == 16 {
                                "aligned v128 load address is not 16-byte aligned"
                            } else {
                                "aligned vector load address is not 32-byte aligned"
                            }));
                        }
                        let value = self.memory_slice(address, vector_bytes)?;
                        vr[rd][..vector_bytes].copy_from_slice(value);
                        vr[rd][vector_bytes..].fill(0);
                    } else {
                        if opcode == 0x2F && !address.is_multiple_of(vector_bytes as u64) {
                            return Err(error(if vector_bytes == 16 {
                                "aligned v128 store address is not 16-byte aligned"
                            } else {
                                "aligned vector store address is not 32-byte aligned"
                            }));
                        }
                        self.store_vector(address, &vr[rd], vector_bytes)?;
                    }
                    pc = next_pc;
                }
                0x31 | 0x32 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let displacement = sign_extend((word >> 4) & 0xFFF, 12);
                    let address = checked_address(regs[ra], displacement)?;
                    let type4 = (word & 0xF) as u8;
                    let width = lane_width(type4)?;
                    for lane in 0..vector_bytes / width {
                        if vr[14][lane * width] == 0 {
                            if opcode == 0x31 {
                                let start = lane * width;
                                vr[rd][start..start + width].fill(0);
                            }
                            continue;
                        }
                        let lane_address = address
                            .checked_add((lane * width) as u64)
                            .ok_or_else(|| error("masked vector lane address overflows"))?;
                        if opcode == 0x31 {
                            let value = self.memory_slice(lane_address, width)?;
                            let start = lane * width;
                            vr[rd][start..start + width].copy_from_slice(value);
                        } else {
                            self.store_scalar(
                                lane_address,
                                width,
                                vector_read_lane(&vr, rd, lane, width),
                            )?;
                        }
                    }
                    if opcode == 0x31 {
                        vr[rd][vector_bytes..].fill(0);
                    }
                    pc = next_pc;
                }
                0x33..=0x37 => {
                    execute_atomic(self, &mut regs, opcode, word)?;
                    pc = next_pc;
                }
                0x38..=0x3B => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    execute_fp_binary(
                        &mut vr,
                        &mut regs,
                        opcode,
                        rd,
                        ra,
                        rb,
                        ((word >> 8) & 0xF) as u8,
                    )?;
                    pc = next_pc;
                }
                0x3C => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let rc = ((word >> 8) & 0xF) as usize;
                    execute_fp_fma(&mut vr, &mut regs, rd, ra, rb, rc, word as u8)?;
                    pc = next_pc;
                }
                0x3D => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    execute_fp_unary(
                        &mut vr,
                        &mut regs,
                        rd,
                        ra,
                        ((word >> 8) & 0xF) as u8,
                        |v| v.sqrt(),
                        |v| v.sqrt(),
                    )?;
                    pc = next_pc;
                }
                0x3E => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let negate = word & 1 != 0;
                    execute_fp_unary(
                        &mut vr,
                        &mut regs,
                        rd,
                        ra,
                        ((word >> 8) & 0xF) as u8,
                        |v| if negate { -v } else { v.abs() },
                        |v| if negate { -v } else { v.abs() },
                    )?;
                    pc = next_pc;
                }
                0x3F..=0x41 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    execute_fp_special_binary(&mut vr, &mut regs, opcode, rd, ra, rb, type4)?;
                    pc = next_pc;
                }
                0x42 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let round_mode = (word & 0x3) as u8;
                    execute_fp_unary(
                        &mut vr,
                        &mut regs,
                        rd,
                        ra,
                        ((word >> 8) & 0xF) as u8,
                        |v| round_float32(v, round_mode),
                        |v| round_float64(v, round_mode),
                    )?;
                    pc = next_pc;
                }
                0x43 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    regs[rd] = u64::from(compare_fp(
                        &vr,
                        &regs,
                        ra,
                        rb,
                        ((word >> 8) & 0xF) as u8,
                        (word & 0xF) as u8,
                    )?);
                    pc = next_pc;
                }
                0x44 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let rc = ((word >> 8) & 0xF) as usize;
                    let type4 = ((word >> 4) & 0xF) as u8;
                    if type4 == GPR_F32_SELECTOR {
                        regs[rd] = if regs[rc] != 0 {
                            regs[ra] as u32 as u64
                        } else {
                            regs[rb] as u32 as u64
                        };
                    } else {
                        copy_fp_lane(&mut vr, rd, if regs[rc] != 0 { ra } else { rb }, type4)?;
                    }
                    pc = next_pc;
                }
                0x45 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    let value = regs[ra];
                    execute_i2f(&mut vr, &mut regs, rd, value, type4, word as u8)?;
                    pc = next_pc;
                }
                0x46 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    regs[rd] = execute_f2i(&vr, &regs, ra, ((word >> 8) & 0xF) as u8, word as u8)?;
                    pc = next_pc;
                }
                0x47 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    execute_f2f(
                        &mut vr,
                        &mut regs,
                        rd,
                        ra,
                        ((word >> 8) & 0xF) as u8,
                        word as u8,
                    )?;
                    pc = next_pc;
                }
                0x4C => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let source = vr[ra];
                    vr[rd][..vector_bytes].copy_from_slice(&source[..vector_bytes]);
                    vr[rd][vector_bytes..].fill(0);
                    pc = next_pc;
                }
                0x4D..=0x50 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    execute_vector_binary(
                        &mut vr,
                        opcode,
                        rd,
                        ra,
                        rb,
                        ((word >> 8) & 0xF) as u8,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x51 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let rc = ((word >> 8) & 0xF) as usize;
                    execute_vector_fma(&mut vr, rd, ra, rb, rc, word as u8, vector_bytes)?;
                    pc = next_pc;
                }
                0x52 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    execute_vector_sqrt(&mut vr, rd, ra, ((word >> 8) & 0xF) as u8, vector_bytes)?;
                    pc = next_pc;
                }
                0x53 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    execute_vector_sign(
                        &mut vr,
                        rd,
                        ra,
                        ((word >> 8) & 0xF) as u8,
                        word & 1 != 0,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x54 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let lhs = vr[ra];
                    let rhs = vr[rb];
                    match word & 0x3 {
                        0 => vr[rd][..vector_bytes]
                            .iter_mut()
                            .zip(lhs[..vector_bytes].iter().zip(rhs[..vector_bytes].iter()))
                            .for_each(|(dst, (a, b))| *dst = a & b),
                        1 => vr[rd][..vector_bytes]
                            .iter_mut()
                            .zip(lhs[..vector_bytes].iter().zip(rhs[..vector_bytes].iter()))
                            .for_each(|(dst, (a, b))| *dst = a | b),
                        2 => vr[rd][..vector_bytes]
                            .iter_mut()
                            .zip(lhs[..vector_bytes].iter().zip(rhs[..vector_bytes].iter()))
                            .for_each(|(dst, (a, b))| *dst = a ^ b),
                        3 => vr[rd][..vector_bytes]
                            .iter_mut()
                            .zip(lhs[..vector_bytes].iter())
                            .for_each(|(dst, a)| *dst = !a),
                        _ => unreachable!(),
                    }
                    vr[rd][vector_bytes..].fill(0);
                    pc = next_pc;
                }
                0x55 | 0x56 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    execute_vector_minmax(
                        &mut vr,
                        opcode,
                        rd,
                        ra,
                        rb,
                        ((word >> 8) & 0xF) as u8,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x57 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    execute_vector_round(&mut vr, rd, ra, type4, (word & 0x3) as u8, vector_bytes)?;
                    pc = next_pc;
                }
                0x58 | 0x59 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let count_source = if opcode == 0x58 {
                        VectorShiftCount::Uniform(regs[rb])
                    } else {
                        VectorShiftCount::PerLane(rb)
                    };
                    execute_vector_shift(
                        &mut vr,
                        rd,
                        ra,
                        ((word >> 8) & 0xF) as u8,
                        word as u8,
                        count_source,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x5A => {
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    execute_vector_compare(
                        &mut vr,
                        ra,
                        rb,
                        ((word >> 8) & 0xF) as u8,
                        word as u8,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x5B => {
                    let remaining = regs[((word >> 16) & 0xF) as usize] as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    let width = lane_width(type4)?;
                    vr[14].fill(0);
                    for lane in 0..remaining.min(vector_bytes / width) {
                        let start = lane * width;
                        vr[14][start..start + width].fill(u8::MAX);
                    }
                    vr[14][vector_bytes..].fill(0);
                    pc = next_pc;
                }
                0x5C => {
                    let rb = ((word >> 12) & 0xF) as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    let op = (word & 0xFF) as u8;
                    match op {
                        3 => {
                            for byte in &mut vr[14][..vector_bytes] {
                                *byte = !*byte;
                            }
                            vr[14][vector_bytes..].fill(0);
                        }
                        0 | 1 | 2 | 4 => {
                            let width = lane_width(type4)?;
                            let bitmask = regs[rb];
                            for lane in 0..vector_bytes / width {
                                let start = lane * width;
                                let rhs = (bitmask >> lane) & 1 != 0;
                                let lhs = vr[14][start] != 0;
                                let active = match op {
                                    0 => lhs && rhs,
                                    1 => lhs || rhs,
                                    2 => lhs ^ rhs,
                                    4 => rhs,
                                    _ => unreachable!(),
                                };
                                vr[14][start..start + width].fill(if active { u8::MAX } else { 0 });
                            }
                            vr[14][vector_bytes..].fill(0);
                        }
                        _ => return Err(error("invalid vector mask operation")),
                    }
                    pc = next_pc;
                }
                0x5D => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    let width = lane_width(type4)?;
                    let lane_count = vector_bytes / width;
                    regs[rd] = match word & 0x3 {
                        0 => u64::from((0..lane_count).any(|lane| vr[14][lane * width] != 0)),
                        1 => u64::from((0..lane_count).all(|lane| vr[14][lane * width] != 0)),
                        2 => (0..lane_count).fold(0u64, |bits, lane| {
                            bits | (u64::from(vr[14][lane * width] != 0) << lane)
                        }),
                        _ => unreachable!(),
                    };
                    pc = next_pc;
                }
                0x5E => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    let width = lane_width(type4)?;
                    for lane in 0..(vector_bytes / width) {
                        let start = lane * width;
                        let end = start + width;
                        let source = if vr[14][start] != 0 { ra } else { rb };
                        let mut selected = [0; 8];
                        selected[..width].copy_from_slice(&vr[source][start..end]);
                        vr[rd][start..end].copy_from_slice(&selected[..width]);
                    }
                    vr[rd][vector_bytes..].fill(0);
                    pc = next_pc;
                }
                0x5F => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    let width = lane_width(type4)?;
                    let value = if word & 0x80 == 0 {
                        regs[ra]
                    } else {
                        vector_read_lane(&vr, ra, (word & 0x1F) as usize, width)
                    };
                    for lane in 0..vector_bytes / width {
                        vector_write_lane(&mut vr, rd, lane, width, value);
                    }
                    vr[rd][vector_bytes..].fill(0);
                    pc = next_pc;
                }
                0x60 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    let width = lane_width(type4)?;
                    let value = vector_read_lane(&vr, ra, (word & 0x1F) as usize, width);
                    if word & 0x80 == 0 {
                        regs[rd] = value;
                    } else {
                        vector_write_lane(&mut vr, rd, 0, width, value);
                        vr[rd][vector_bytes..].fill(0);
                    }
                    pc = next_pc;
                }
                0x61 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    let width = lane_width(type4)?;
                    let lane = (word & 0x1F) as usize;
                    let inserted = if word & 0x80 == 0 {
                        regs[rb]
                    } else {
                        vector_read_lane(&vr, rb, 0, width)
                    };
                    let source = vr[ra];
                    vr[rd][..vector_bytes].copy_from_slice(&source[..vector_bytes]);
                    vector_write_lane(&mut vr, rd, lane, width, inserted);
                    vr[rd][vector_bytes..].fill(0);
                    pc = next_pc;
                }
                0x64 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let width = lane_width(((word >> 8) & 0xF) as u8)?;
                    let source = vr[ra];
                    for lane in 0..vector_bytes / width {
                        let source_lane = vector_bytes / width - 1 - lane;
                        let start = source_lane * width;
                        let value = u64::from_le_bytes({
                            let mut bytes = [0; 8];
                            bytes[..width].copy_from_slice(&source[start..start + width]);
                            bytes
                        });
                        vector_write_lane(&mut vr, rd, lane, width, value);
                    }
                    pc = next_pc;
                }
                0x62 | 0x63 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    execute_vector_zip(
                        &mut vr,
                        opcode,
                        rd,
                        ra,
                        rb,
                        ((word >> 8) & 0xF) as u8,
                        word as u8,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x65 | 0x66 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    execute_vector_permute(
                        &mut vr,
                        opcode,
                        rd,
                        ra,
                        rb,
                        ((word >> 8) & 0xF) as u8,
                        word as u8,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x67 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    execute_vector_reduce(
                        &mut vr,
                        rd,
                        ra,
                        ((word >> 8) & 0xF) as u8,
                        word as u8,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x68 | 0x69 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    execute_vector_conversion(
                        &mut vr,
                        opcode,
                        rd,
                        ra,
                        ((word >> 8) & 0xF) as u8,
                        word as u8,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x6A | 0x6B => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    execute_vector_widen_narrow(
                        &mut vr,
                        opcode,
                        rd,
                        ra,
                        rb,
                        ((word >> 8) & 0xF) as u8,
                        word as u8,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x6C => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    execute_vector_average(
                        &mut vr,
                        rd,
                        ra,
                        rb,
                        ((word >> 8) & 0xF) as u8,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x6D => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    let flags = word as u8;
                    let scale = u32::from(flags & 0x3);
                    let masked = flags & 0x4 != 0;
                    let unsigned_index = flags & 0x8 != 0;
                    let width = lane_width(type4)?;
                    let base = regs[ra];
                    let indices = vr[rb];
                    let mut result = [0u8; 32];
                    for lane in 0..vector_bytes / width {
                        let start = lane * width;
                        if masked && vr[14][start] == 0 {
                            continue;
                        }
                        let mut index_bytes = [0u8; 8];
                        index_bytes[..width].copy_from_slice(&indices[start..start + width]);
                        let raw_index = u64::from_le_bytes(index_bytes);
                        let address = if unsigned_index {
                            let displacement = raw_index
                                .checked_mul(1u64 << scale)
                                .ok_or_else(|| error("vector gather offset overflows"))?;
                            base.checked_add(displacement)
                                .ok_or_else(|| error("vector gather address overflows"))?
                        } else {
                            let signed_index = sign_extend_width(raw_index, (width * 8) as u32);
                            let displacement = i128::from(signed_index) << scale;
                            let address = i128::from(base) + displacement;
                            u64::try_from(address)
                                .map_err(|_| error("vector gather address overflows"))?
                        };
                        let slice = self.memory_slice(address, width)?;
                        result[start..start + width].copy_from_slice(slice);
                    }
                    vr[rd] = result;
                    pc = next_pc;
                }
                0x6E => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let rc = ((word >> 8) & 0xF) as usize;
                    execute_vector_dot4(&mut vr, rd, ra, rb, rc, word as u8, vector_bytes)?;
                    pc = next_pc;
                }
                0x6F => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    execute_vector_popcnt(
                        &mut vr,
                        rd,
                        ra,
                        ((word >> 8) & 0xF) as u8,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x80 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    execute_vector_extmul(
                        &mut vr,
                        rd,
                        ra,
                        rb,
                        ((word >> 8) & 0xF) as u8,
                        word as u8,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x82 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    execute_vector_q15(&mut vr, rd, ra, rb, vector_bytes)?;
                    pc = next_pc;
                }
                0x84 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    execute_vector_dot2_i16(&mut vr, rd, ra, rb, vector_bytes)?;
                    pc = next_pc;
                }
                0x86 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    execute_vector_extadd_pair(
                        &mut vr,
                        rd,
                        ra,
                        ((word >> 8) & 0xF) as u8,
                        vector_bytes,
                    )?;
                    pc = next_pc;
                }
                0x30 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let offset = (word & 0x000F_FFFF) as usize;
                    vr[rd][..vector_bytes]
                        .copy_from_slice(&self.rodata[offset..offset + vector_bytes]);
                    vr[rd][vector_bytes..].fill(0);
                    pc = next_pc;
                }
                0x49 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    regs[rd] = match (word >> 8) & 0xF {
                        4 | 5 => (regs[ra] as u32).swap_bytes() as u64,
                        6 | 7 => regs[ra].swap_bytes(),
                        _ => unreachable!(),
                    };
                    pc = next_pc;
                }
                0x48 | 0x7A => pc = next_pc,
                0x7B | 0x7C => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    regs[rd] = if opcode == 0x7B {
                        pext64(regs[ra], regs[rb])
                    } else {
                        pdep64(regs[ra], regs[rb])
                    };
                    pc = next_pc;
                }
                0x7D => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let type4 = ((word >> 8) & 0xF) as u8;
                    let width = 1usize << (type4 >> 1);
                    regs[rd] = u64::from(crc32c_update(regs[ra] as u32, regs[rb], width));
                    pc = next_pc;
                }
                0x4A | 0x4B => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let i32_mode = ((word >> 8) & 0xF) as u8 == I32_SELECTOR;
                    regs[rd] = if i32_mode {
                        let count = (regs[rb] as u32) & 31;
                        let value = regs[ra] as u32;
                        u64::from(if opcode == 0x4A {
                            value.rotate_left(count)
                        } else {
                            value.rotate_right(count)
                        })
                    } else {
                        let count = (regs[rb] & 63) as u32;
                        if opcode == 0x4A {
                            regs[ra].rotate_left(count)
                        } else {
                            regs[ra].rotate_right(count)
                        }
                    };
                    pc = next_pc;
                }
                0x70 | 0x71 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let scale = word & 0x3;
                    let displacement = regs[rb]
                        .checked_mul(1u64 << scale)
                        .ok_or_else(|| error("scaled memory offset overflows"))?;
                    let address = regs[ra]
                        .checked_add(displacement)
                        .ok_or_else(|| error("memory address overflows"))?;
                    let (width, signed) = scalar_memory_type(((word >> 8) & 0xF) as u8)?;
                    if opcode == 0x70 {
                        regs[rd] = self.load_scalar(address, width, signed)?;
                    } else {
                        self.store_scalar(address, width, regs[rd])?;
                    }
                    pc = next_pc;
                }
                0x72 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    regs[rd] = (self.globals.as_ptr() as usize as u64)
                        .checked_add((word & 0x000F_FFFF) as u64)
                        .ok_or_else(|| error("global address overflows"))?;
                    pc = next_pc;
                }
                0x73 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    regs[rd] = (word & 0x000F_FFFF) as u64;
                    pc = next_pc;
                }
                0x74 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let offset = (word & 0x000F_FFFF) as u64;
                    let base = self.ensure_current_tls()?;
                    regs[rd] = base
                        .checked_add(offset)
                        .ok_or_else(|| error("TLS address overflows"))?;
                    pc = next_pc;
                }
                0x75 => {
                    let rd = ((word >> 20) & 0xF) as usize;
                    let ra = ((word >> 16) & 0xF) as usize;
                    let rb = ((word >> 12) & 0xF) as usize;
                    let rc = ((word >> 8) & 0xF) as usize;
                    let (result, overflow) = alu_overflow(
                        regs[ra],
                        regs[rb],
                        (word & 0x3) as u8,
                        word & 0x4 != 0,
                        word & 0x8 != 0,
                    )?;
                    regs[rd] = result;
                    regs[rc] = u64::from(overflow);
                    pc = next_pc;
                }
                0x77 => {
                    let tag_index = (word & 0x000F_FFFF) as usize;
                    let tag = self
                        .tags
                        .get(tag_index)
                        .ok_or_else(|| error("exception tag index is out of bounds"))?;
                    let signature = &self.signatures[tag.signature_index];
                    let exception = capture_exception(tag_index, signature, &regs, &vr);
                    self.unwind_exception(
                        exception,
                        &mut function_index,
                        &mut pc,
                        &mut call_stack,
                        &mut regs,
                        &mut vr,
                        &mut function_entry_sp,
                        &mut max_frame_depth,
                    )?;
                }
                0x78 => {
                    let ra = ((word >> 16) & 0xF) as usize;
                    let handle = regs[ra];
                    if handle == 0 {
                        return Err(error("KBC trap: null exnref in eh.throw.ref"));
                    }
                    let exception = self.live_exceptions.remove(&handle).ok_or_else(|| {
                        error("KBC trap: invalid or already dropped exnref in eh.throw.ref")
                    })?;
                    self.unwind_exception(
                        exception,
                        &mut function_index,
                        &mut pc,
                        &mut call_stack,
                        &mut regs,
                        &mut vr,
                        &mut function_entry_sp,
                        &mut max_frame_depth,
                    )?;
                }
                0x79 => {
                    let ra = ((word >> 16) & 0xF) as usize;
                    let handle = regs[ra];
                    if handle != 0 && self.live_exceptions.remove(&handle).is_none() {
                        return Err(error(
                            "KBC trap: invalid or already dropped exnref in eh.drop",
                        ));
                    }
                    pc = next_pc;
                }
                _ => return Err(error(format!("opcode 0x{opcode:02X} is not implemented"))),
            }
        }
    }

    fn ensure_current_tls(&mut self) -> Result<u64, KbcError> {
        let thread_id = std::thread::current().id();
        if let Some(buffer) = self.tls_blocks.get(&thread_id) {
            return Ok(buffer.address());
        }
        let buffer = AlignedBuffer::from_slice(&self.tls_template, 32)?;
        let address = buffer.address();
        self.tls_blocks.insert(thread_id, buffer);
        Ok(address)
    }

    fn allocate_exception(&mut self, exception: ExceptionInstance) -> u64 {
        let handle = self.next_exn_handle;
        self.next_exn_handle = self.next_exn_handle.checked_add(1).unwrap_or(1);
        while self.next_exn_handle == 0 || self.live_exceptions.contains_key(&self.next_exn_handle)
        {
            self.next_exn_handle = self.next_exn_handle.wrapping_add(1).max(1);
        }
        self.live_exceptions.insert(handle, exception);
        handle
    }

    fn find_innermost_region(&self, function_index: usize, pc: usize) -> Option<usize> {
        let mut best: Option<(usize, usize)> = None;
        for (index, region) in self.eh_regions.iter().enumerate() {
            if region.function_index == function_index
                && pc >= region.start_word
                && pc < region.end_word
                && best.is_none_or(|(_, best_depth)| region.depth > best_depth)
            {
                best = Some((index, region.depth));
            }
        }
        best.map(|(index, _)| index)
    }

    #[allow(clippy::too_many_arguments)]
    fn unwind_exception(
        &mut self,
        exception: ExceptionInstance,
        function_index: &mut usize,
        pc: &mut usize,
        call_stack: &mut Vec<CallFrame>,
        regs: &mut [u64; 16],
        vr: &mut [[u8; 32]; 16],
        function_entry_sp: &mut u64,
        max_frame_depth: &mut u64,
    ) -> Result<(), KbcError> {
        let mut current_func = *function_index;
        let mut current_pc = *pc;
        loop {
            let mut region_cursor = self.find_innermost_region(current_func, current_pc);
            while let Some(region_idx) = region_cursor {
                let region = &self.eh_regions[region_idx];
                let clauses = &self.eh_clauses
                    [region.clause_start..region.clause_start + region.clause_count];
                for clause in clauses {
                    let matched = match clause.kind {
                        0 | 1 => clause.tag_index == exception.tag_index as u32,
                        2 | 3 => true,
                        _ => unreachable!(),
                    };
                    if matched {
                        regs[..10].fill(0);
                        for register in &mut vr[..10] {
                            register.fill(0);
                        }
                        vr[14].fill(0);
                        if matches!(clause.kind, 0 | 1) {
                            let signature =
                                &self.signatures[self.tags[exception.tag_index].signature_index];
                            let gpr_count = signature
                                .argument_types
                                .iter()
                                .filter(|ty| matches!(**ty, 0..=7 | 0x10 | 0x14))
                                .count();
                            let vr_count = signature
                                .argument_types
                                .iter()
                                .filter(|ty| matches!(**ty, 8 | 9 | 0x11 | 0x15))
                                .count();
                            regs[..gpr_count].copy_from_slice(&exception.gpr_payload[..gpr_count]);
                            vr[..vr_count].copy_from_slice(&exception.vector_payload[..vr_count]);
                            normalize_vector_signature(&signature.argument_types, vr, 8);
                        }
                        let target_word = clause.target_word;
                        if matches!(clause.kind, 1 | 3) {
                            regs[8] = self.allocate_exception(exception);
                        }
                        *function_index = current_func;
                        *pc = target_word;
                        return Ok(());
                    }
                }
                region_cursor = region.parent_index;
            }

            let Some(frame) = call_stack.pop() else {
                let tag_label = self.tags[exception.tag_index]
                    .name
                    .as_deref()
                    .map(|name| format!("tag {name}"))
                    .unwrap_or_else(|| format!("tag {}", exception.tag_index));
                return Err(error(format!("uncaught KBC exception ({tag_label})")));
            };
            regs[10..14].copy_from_slice(&frame.registers[10..14]);
            regs[15] = frame.registers[15];
            vr[10..14].copy_from_slice(&frame.vector_registers[10..14]);
            current_func = frame.function_index;
            current_pc = frame.return_pc - 1;
            *function_entry_sp = frame.function_entry_sp;
            *max_frame_depth = frame.max_frame_depth;
        }
    }

    fn load_scalar(&self, address: u64, width: usize, signed: bool) -> Result<u64, KbcError> {
        let bytes = self.memory_slice(address, width)?;
        let mut value = 0u64;
        for (index, byte) in bytes.iter().enumerate() {
            value |= u64::from(*byte) << (index * 8);
        }
        if signed && width < 8 {
            let shift = 64 - width * 8;
            value = ((value << shift) as i64 >> shift) as u64;
        }
        Ok(value)
    }

    fn store_scalar(&mut self, address: u64, width: usize, value: u64) -> Result<(), KbcError> {
        let range = memory_range(
            self.globals.as_ptr() as usize as u64,
            self.globals.len(),
            address,
            width,
        );
        if let Some(range) = range {
            for (index, byte) in self.globals[range].iter_mut().enumerate() {
                *byte = (value >> (index * 8)) as u8;
            }
            return Ok(());
        }
        if let Some(range) = self.stack_range(address, width) {
            for (index, byte) in self.stack[range].iter_mut().enumerate() {
                *byte = (value >> (index * 8)) as u8;
            }
            return Ok(());
        }
        let thread_id = std::thread::current().id();
        if let Some(tls) = self.tls_blocks.get_mut(&thread_id)
            && let Some(range) = memory_range(tls.address(), tls.len(), address, width)
        {
            for (index, byte) in tls[range].iter_mut().enumerate() {
                *byte = (value >> (index * 8)) as u8;
            }
            return Ok(());
        }
        Err(error("memory store is outside writable module memory"))
    }

    fn store_vector(
        &mut self,
        address: u64,
        value: &[u8; 32],
        vector_bytes: usize,
    ) -> Result<(), KbcError> {
        let range = memory_range(
            self.globals.as_ptr() as usize as u64,
            self.globals.len(),
            address,
            vector_bytes,
        );
        if let Some(range) = range {
            self.globals[range].copy_from_slice(&value[..vector_bytes]);
            return Ok(());
        }
        if let Some(range) = self.stack_range(address, vector_bytes) {
            self.stack[range].copy_from_slice(&value[..vector_bytes]);
            return Ok(());
        }
        let thread_id = std::thread::current().id();
        if let Some(tls) = self.tls_blocks.get_mut(&thread_id)
            && let Some(range) = memory_range(tls.address(), tls.len(), address, vector_bytes)
        {
            tls[range].copy_from_slice(&value[..vector_bytes]);
            return Ok(());
        }
        Err(error("vector store is outside writable module memory"))
    }

    fn memory_slice(&self, address: u64, width: usize) -> Result<&[u8], KbcError> {
        if let Some(range) = memory_range(
            self.globals.as_ptr() as usize as u64,
            self.globals.len(),
            address,
            width,
        ) {
            return Ok(&self.globals[range]);
        }
        if let Some(range) = memory_range(
            self.rodata.as_ptr() as usize as u64,
            self.rodata.len(),
            address,
            width,
        ) {
            return Ok(&self.rodata[range]);
        }
        if let Some(range) = self.stack_range(address, width) {
            return Ok(&self.stack[range]);
        }
        let thread_id = std::thread::current().id();
        if let Some(tls) = self.tls_blocks.get(&thread_id)
            && let Some(range) = memory_range(tls.address(), tls.len(), address, width)
        {
            return Ok(&tls[range]);
        }
        Err(error("memory load is outside module memory"))
    }

    fn stack_range(&self, address: u64, width: usize) -> Option<std::ops::Range<usize>> {
        let range = memory_range(self.stack_base, STACK_SIZE, address, width)?;
        let prefix = usize::try_from(self.stack_base - self.stack.as_ptr() as u64).ok()?;
        Some(prefix + range.start..prefix + range.end)
    }

    fn atomic_pointer(&mut self, address: u64, width: usize) -> Result<*mut u8, KbcError> {
        if let Some(range) = memory_range(
            self.globals.as_ptr() as usize as u64,
            self.globals.len(),
            address,
            width,
        ) {
            return Ok(self.globals.as_mut_ptr().wrapping_add(range.start));
        }
        if let Some(range) = self.stack_range(address, width) {
            return Ok(self.stack.as_mut_ptr().wrapping_add(range.start));
        }
        let thread_id = std::thread::current().id();
        if let Some(tls) = self.tls_blocks.get_mut(&thread_id)
            && let Some(range) = memory_range(tls.address(), tls.len(), address, width)
        {
            return Ok(tls.as_mut_ptr().wrapping_add(range.start));
        }
        Err(error("atomic access is outside writable module memory"))
    }
}

fn capture_exception(
    tag_index: usize,
    signature: &Signature,
    regs: &[u64; 16],
    vr: &[[u8; 32]; 16],
) -> ExceptionInstance {
    let mut gpr_payload = [0u64; 8];
    let mut vector_payload = [[0u8; 32]; 8];
    let gpr_count = signature
        .argument_types
        .iter()
        .filter(|ty| matches!(**ty, 0..=7 | 0x10 | 0x14))
        .count();
    let vr_count = signature
        .argument_types
        .iter()
        .filter(|ty| matches!(**ty, 8 | 9 | 0x11 | 0x15))
        .count();
    gpr_payload[..gpr_count].copy_from_slice(&regs[..gpr_count]);
    vector_payload[..vr_count].copy_from_slice(&vr[..vr_count]);
    let mut vector_register = 0;
    for ty in &signature.argument_types {
        if matches!(*ty, 8 | 9 | 0x11 | 0x15) {
            if *ty == 0x15 {
                vector_payload[vector_register][16..].fill(0);
            }
            vector_register += 1;
        }
    }
    ExceptionInstance {
        tag_index,
        gpr_payload,
        vector_payload,
    }
}

fn restore_tail_callee_saved(
    regs: &mut [u64; 16],
    vectors: &mut [[u8; 32]; 16],
    call_stack: &[CallFrame],
    mask: u32,
) {
    if let Some(caller) = call_stack.last() {
        for register in 10..=13 {
            if mask & (1 << register) != 0 {
                regs[register] = caller.registers[register];
            }
            if mask & (1 << (register + 16)) != 0 {
                vectors[register] = caller.vector_registers[register];
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_relocations(
    bytes: &[u8],
    rodata: &mut [u8],
    globals: &mut [u8],
    tls_template: &mut [u8],
    data_size: usize,
    bss_size: usize,
    tdata_size: usize,
    function_count: usize,
) -> Result<(), KbcError> {
    if !bytes.len().is_multiple_of(16) {
        return Err(error(".reloc must contain complete 16-byte records"));
    }

    let mut targets = std::collections::HashSet::new();
    for (index, record) in bytes.chunks_exact(16).enumerate() {
        let target_section = read_u32(record, 0)?;
        let target_offset = read_u32(record, 4)? as usize;
        let kind = read_u32(record, 8)?;
        let source_ref = read_u32(record, 12)? as usize;
        if !target_offset.is_multiple_of(8) {
            return Err(error(format!(
                "relocation {index} target is not 8-byte aligned"
            )));
        }
        if !targets.insert((target_section, target_offset)) {
            return Err(error(format!(
                "relocation {index} duplicates an earlier target"
            )));
        }

        let value = match kind {
            0 if source_ref < data_size => (globals.as_ptr() as usize)
                .checked_add(source_ref)
                .ok_or_else(|| error(format!("relocation {index} address overflows")))?
                as u64,
            1 if source_ref < bss_size => (globals.as_ptr() as usize)
                .checked_add(data_size)
                .and_then(|base| base.checked_add(source_ref))
                .ok_or_else(|| error(format!("relocation {index} address overflows")))?
                as u64,
            2 if source_ref < rodata.len() => (rodata.as_ptr() as usize)
                .checked_add(source_ref)
                .ok_or_else(|| error(format!("relocation {index} address overflows")))?
                as u64,
            3 if source_ref < function_count => source_ref as u64,
            0..=3 => {
                return Err(error(format!(
                    "relocation {index} source reference is out of bounds"
                )));
            }
            _ => {
                return Err(error(format!(
                    "relocation {index} has an unknown kind {kind}"
                )));
            }
        };
        let target_end = target_offset
            .checked_add(8)
            .ok_or_else(|| error(format!("relocation {index} target overflows")))?;
        let target = match target_section {
            1 => rodata
                .get_mut(target_offset..target_end)
                .ok_or_else(|| error(format!("relocation {index} target is outside .rodata")))?,
            2 if target_end <= data_size => globals
                .get_mut(target_offset..target_end)
                .ok_or_else(|| error(format!("relocation {index} target is outside .data")))?,
            2 => return Err(error(format!("relocation {index} target is outside .data"))),
            12 if target_end <= tdata_size => tls_template
                .get_mut(target_offset..target_end)
                .ok_or_else(|| error(format!("relocation {index} target is outside .tdata")))?,
            12 => {
                return Err(error(format!(
                    "relocation {index} target is outside .tdata"
                )));
            }
            _ => {
                return Err(error(format!(
                    "relocation {index} targets unsupported section {target_section}"
                )));
            }
        };
        target.copy_from_slice(&value.to_le_bytes());
    }
    Ok(())
}

fn optional_section_slice<'a>(
    bytes: &'a [u8],
    sections: &[Option<(usize, usize)>; 16],
    kind: usize,
) -> Result<&'a [u8], KbcError> {
    match sections[kind] {
        Some((offset, size)) => bytes
            .get(offset..offset + size)
            .ok_or_else(|| error(format!("section {kind} is out of bounds"))),
        None => Ok(&[]),
    }
}

fn scalar_memory_type(type4: u8) -> Result<(usize, bool), KbcError> {
    let width = match type4 {
        0 | 1 => 1,
        2 | 3 => 2,
        4 | 5 => 4,
        6 | 7 => 8,
        _ => return Err(error("invalid scalar memory type")),
    };
    Ok((width, type4.is_multiple_of(2)))
}

fn checked_address(base: u64, displacement: i64) -> Result<u64, KbcError> {
    if displacement >= 0 {
        base.checked_add(displacement as u64)
    } else {
        base.checked_sub(displacement.unsigned_abs())
    }
    .ok_or_else(|| error("memory address overflows"))
}

fn memory_range(
    base: u64,
    len: usize,
    address: u64,
    width: usize,
) -> Option<std::ops::Range<usize>> {
    let end = address.checked_add(width as u64)?;
    let memory_end = base.checked_add(len as u64)?;
    if width == 0 || address < base || end > memory_end {
        return None;
    }
    let start = usize::try_from(address - base).ok()?;
    Some(start..start + width)
}

fn alu_overflow(
    a: u64,
    b: u64,
    operation: u8,
    signed: bool,
    width32: bool,
) -> Result<(u64, bool), KbcError> {
    if operation > 2 {
        return Err(error("invalid alu.ovf operation"));
    }

    if width32 {
        if signed {
            let a = a as u32 as i32;
            let b = b as u32 as i32;
            let (result, overflow) = match operation {
                0 => (a.wrapping_add(b), a.checked_add(b).is_none()),
                1 => (a.wrapping_sub(b), a.checked_sub(b).is_none()),
                2 => (a.wrapping_mul(b), a.checked_mul(b).is_none()),
                _ => unreachable!(),
            };
            Ok((result as i64 as u64, overflow))
        } else {
            let a = a as u32;
            let b = b as u32;
            let (result, overflow) = match operation {
                0 => a.overflowing_add(b),
                1 => a.overflowing_sub(b),
                2 => a.overflowing_mul(b),
                _ => unreachable!(),
            };
            Ok((u64::from(result), overflow))
        }
    } else if signed {
        let a = a as i64;
        let b = b as i64;
        let (result, overflow) = match operation {
            0 => (a.wrapping_add(b), a.checked_add(b).is_none()),
            1 => (a.wrapping_sub(b), a.checked_sub(b).is_none()),
            2 => (a.wrapping_mul(b), a.checked_mul(b).is_none()),
            _ => unreachable!(),
        };
        Ok((result as u64, overflow))
    } else {
        let (result, overflow) = match operation {
            0 => a.overflowing_add(b),
            1 => a.overflowing_sub(b),
            2 => a.overflowing_mul(b),
            _ => unreachable!(),
        };
        Ok((result, overflow))
    }
}

fn bitcast_width(type4: u8) -> Result<usize, KbcError> {
    match type4 {
        4 | 8 => Ok(4),
        6 | 9 => Ok(8),
        _ => Err(error("invalid bitcast type")),
    }
}

fn fp_width(type4: u8) -> Result<usize, KbcError> {
    match type4 {
        8 | GPR_F32_SELECTOR => Ok(4),
        9 => Ok(8),
        _ => Err(error("invalid scalar floating-point type")),
    }
}

fn read_fp32(vr: &[[u8; 32]; 16], register: usize) -> f32 {
    f32::from_bits(u32::from_le_bytes(
        vr[register][..4].try_into().expect("4-byte lane"),
    ))
}

fn read_fp64(vr: &[[u8; 32]; 16], register: usize) -> f64 {
    f64::from_bits(u64::from_le_bytes(
        vr[register][..8].try_into().expect("8-byte lane"),
    ))
}

fn write_fp32(vr: &mut [[u8; 32]; 16], register: usize, value: f32) {
    vr[register][..4].copy_from_slice(&value.to_bits().to_le_bytes());
}

fn write_fp64(vr: &mut [[u8; 32]; 16], register: usize, value: f64) {
    vr[register][..8].copy_from_slice(&value.to_bits().to_le_bytes());
}

fn read_gpr_fp32(regs: &[u64; 16], register: usize) -> f32 {
    f32::from_bits(regs[register] as u32)
}

fn write_gpr_fp32(regs: &mut [u64; 16], register: usize, value: f32) {
    regs[register] = u64::from(value.to_bits());
}

fn execute_fp_binary(
    vr: &mut [[u8; 32]; 16],
    regs: &mut [u64; 16],
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
) -> Result<(), KbcError> {
    fp_width(type4)?;
    if type4 == GPR_F32_SELECTOR {
        let a = read_gpr_fp32(regs, ra);
        let b = read_gpr_fp32(regs, rb);
        let result = match opcode {
            0x38 => a + b,
            0x39 => a - b,
            0x3A => a * b,
            0x3B => a / b,
            _ => unreachable!(),
        };
        write_gpr_fp32(regs, rd, result);
    } else if type4 == 8 {
        let a = read_fp32(vr, ra);
        let b = read_fp32(vr, rb);
        let result = match opcode {
            0x38 => a + b,
            0x39 => a - b,
            0x3A => a * b,
            0x3B => a / b,
            _ => unreachable!(),
        };
        write_fp32(vr, rd, result);
    } else {
        let a = read_fp64(vr, ra);
        let b = read_fp64(vr, rb);
        let result = match opcode {
            0x38 => a + b,
            0x39 => a - b,
            0x3A => a * b,
            0x3B => a / b,
            _ => unreachable!(),
        };
        write_fp64(vr, rd, result);
    }
    Ok(())
}

fn execute_fp_fma(
    vr: &mut [[u8; 32]; 16],
    regs: &mut [u64; 16],
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    flags: u8,
) -> Result<(), KbcError> {
    let type4 = flags >> 4;
    fp_width(type4)?;
    match type4 {
        GPR_F32_SELECTOR => {
            let a = read_gpr_fp32(regs, ra);
            let b = read_gpr_fp32(regs, rb);
            let c = read_gpr_fp32(regs, rc);
            let result = match flags & 0x3 {
                0 => a.mul_add(b, c),
                1 => a.mul_add(b, -c),
                2 => (-a).mul_add(b, c),
                3 => (-a).mul_add(b, -c),
                _ => unreachable!(),
            };
            write_gpr_fp32(regs, rd, result);
        }
        8 => {
            let a = read_fp32(vr, ra);
            let b = read_fp32(vr, rb);
            let c = read_fp32(vr, rc);
            let result = match flags & 0x3 {
                0 => a.mul_add(b, c),
                1 => a.mul_add(b, -c),
                2 => (-a).mul_add(b, c),
                3 => (-a).mul_add(b, -c),
                _ => unreachable!(),
            };
            write_fp32(vr, rd, result);
        }
        9 => {
            let a = read_fp64(vr, ra);
            let b = read_fp64(vr, rb);
            let c = read_fp64(vr, rc);
            let result = match flags & 0x3 {
                0 => a.mul_add(b, c),
                1 => a.mul_add(b, -c),
                2 => (-a).mul_add(b, c),
                3 => (-a).mul_add(b, -c),
                _ => unreachable!(),
            };
            write_fp64(vr, rd, result);
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn execute_fp_unary<F32, F64>(
    vr: &mut [[u8; 32]; 16],
    regs: &mut [u64; 16],
    rd: usize,
    ra: usize,
    type4: u8,
    operation32: F32,
    operation64: F64,
) -> Result<(), KbcError>
where
    F32: Fn(f32) -> f32,
    F64: Fn(f64) -> f64,
{
    fp_width(type4)?;
    if type4 == GPR_F32_SELECTOR {
        let value = read_gpr_fp32(regs, ra);
        write_gpr_fp32(regs, rd, operation32(value));
    } else if type4 == 8 {
        write_fp32(vr, rd, operation32(read_fp32(vr, ra)));
    } else {
        write_fp64(vr, rd, operation64(read_fp64(vr, ra)));
    }
    Ok(())
}

fn fp_min32(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        b
    } else if b.is_nan() {
        a
    } else if a == 0.0 && b == 0.0 && (a.is_sign_negative() || b.is_sign_negative()) {
        -0.0
    } else if a < b {
        a
    } else {
        b
    }
}

fn fp_max32(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        b
    } else if b.is_nan() {
        a
    } else if a == 0.0 && b == 0.0 && (a.is_sign_positive() || b.is_sign_positive()) {
        0.0
    } else if a > b {
        a
    } else {
        b
    }
}

fn fp_min64(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        b
    } else if b.is_nan() {
        a
    } else if a == 0.0 && b == 0.0 && (a.is_sign_negative() || b.is_sign_negative()) {
        -0.0
    } else if a < b {
        a
    } else {
        b
    }
}

fn fp_max64(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        b
    } else if b.is_nan() {
        a
    } else if a == 0.0 && b == 0.0 && (a.is_sign_positive() || b.is_sign_positive()) {
        0.0
    } else if a > b {
        a
    } else {
        b
    }
}

fn execute_fp_special_binary(
    vr: &mut [[u8; 32]; 16],
    regs: &mut [u64; 16],
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
) -> Result<(), KbcError> {
    fp_width(type4)?;
    if type4 == GPR_F32_SELECTOR {
        let a = read_gpr_fp32(regs, ra);
        let b = read_gpr_fp32(regs, rb);
        let result = match opcode {
            0x3F => a.copysign(b),
            0x40 => fp_min32(a, b),
            0x41 => fp_max32(a, b),
            _ => unreachable!(),
        };
        write_gpr_fp32(regs, rd, result);
    } else if type4 == 8 {
        let a = read_fp32(vr, ra);
        let b = read_fp32(vr, rb);
        let result = match opcode {
            0x3F => a.copysign(b),
            0x40 => fp_min32(a, b),
            0x41 => fp_max32(a, b),
            _ => unreachable!(),
        };
        write_fp32(vr, rd, result);
    } else {
        let a = read_fp64(vr, ra);
        let b = read_fp64(vr, rb);
        let result = match opcode {
            0x3F => a.copysign(b),
            0x40 => fp_min64(a, b),
            0x41 => fp_max64(a, b),
            _ => unreachable!(),
        };
        write_fp64(vr, rd, result);
    }
    Ok(())
}

fn round_float32(value: f32, mode: u8) -> f32 {
    match mode {
        0 => value.floor(),
        1 => value.ceil(),
        2 => value.trunc(),
        3 => value.round_ties_even(),
        _ => unreachable!(),
    }
}

fn round_float64(value: f64, mode: u8) -> f64 {
    match mode {
        0 => value.floor(),
        1 => value.ceil(),
        2 => value.trunc(),
        3 => value.round_ties_even(),
        _ => unreachable!(),
    }
}

fn compare_fp(
    vr: &[[u8; 32]; 16],
    regs: &[u64; 16],
    ra: usize,
    rb: usize,
    type4: u8,
    condition: u8,
) -> Result<bool, KbcError> {
    let (a, b) = match type4 {
        8 => (f64::from(read_fp32(vr, ra)), f64::from(read_fp32(vr, rb))),
        9 => (read_fp64(vr, ra), read_fp64(vr, rb)),
        GPR_F32_SELECTOR => (
            f64::from(read_gpr_fp32(regs, ra)),
            f64::from(read_gpr_fp32(regs, rb)),
        ),
        _ => return Err(error("invalid scalar floating-point type")),
    };
    Ok(match condition {
        0 => a == b,
        1 => a != b,
        2 => a < b,
        3 => a >= b,
        4 => a <= b,
        5 => a > b,
        _ => return Err(error("invalid floating-point comparison condition")),
    })
}

fn copy_fp_lane(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    source: usize,
    type4: u8,
) -> Result<(), KbcError> {
    let width = fp_width(type4)?;
    let mut lane = [0; 8];
    lane[..width].copy_from_slice(&vr[source][..width]);
    vr[rd][..width].copy_from_slice(&lane[..width]);
    Ok(())
}

fn execute_i2f(
    vr: &mut [[u8; 32]; 16],
    regs: &mut [u64; 16],
    rd: usize,
    value: u64,
    type4: u8,
    flags: u8,
) -> Result<(), KbcError> {
    fp_width(type4)?;
    let width = match (flags >> 1) & 0x3 {
        0 => 64,
        1 => 32,
        2 => 16,
        3 => 8,
        _ => unreachable!(),
    };
    if type4 == GPR_F32_SELECTOR {
        let result = if flags & 1 == 0 {
            sign_extend_width(value, width) as f32
        } else {
            (value & integer_width_mask(width)) as f32
        };
        write_gpr_fp32(regs, rd, result);
    } else if type4 == 8 {
        let result = if flags & 1 == 0 {
            sign_extend_width(value, width) as f32
        } else {
            (value & integer_width_mask(width)) as f32
        };
        write_fp32(vr, rd, result);
    } else {
        let result = if flags & 1 == 0 {
            sign_extend_width(value, width) as f64
        } else {
            (value & integer_width_mask(width)) as f64
        };
        write_fp64(vr, rd, result);
    }
    Ok(())
}

fn execute_f2i(
    vr: &[[u8; 32]; 16],
    regs: &[u64; 16],
    ra: usize,
    type4: u8,
    flags: u8,
) -> Result<u64, KbcError> {
    fp_width(type4)?;
    let value = if type4 == 8 {
        f64::from(read_fp32(vr, ra))
    } else if type4 == GPR_F32_SELECTOR {
        f64::from(read_gpr_fp32(regs, ra))
    } else {
        read_fp64(vr, ra)
    };
    let width = match (flags >> 1) & 0x3 {
        0 => 64,
        1 => 32,
        2 => 16,
        3 => 8,
        _ => unreachable!(),
    };
    if flags & 1 == 0 {
        let integer = value as i64;
        if width == 64 {
            Ok(integer as u64)
        } else {
            let shift = 64 - width;
            let min = i64::MIN >> shift;
            let max = i64::MAX >> shift;
            let result = integer.clamp(min, max) as u64;
            if type4 == GPR_F32_SELECTOR && width == 32 {
                Ok(result as u32 as u64)
            } else {
                Ok(result)
            }
        }
    } else {
        let integer = value as u64;
        if width == 64 {
            Ok(integer)
        } else {
            let result = integer.min(integer_width_mask(width));
            if type4 == GPR_F32_SELECTOR && width == 32 {
                Ok(result as u32 as u64)
            } else {
                Ok(result)
            }
        }
    }
}

fn execute_f2f(
    vr: &mut [[u8; 32]; 16],
    regs: &mut [u64; 16],
    rd: usize,
    ra: usize,
    target_type: u8,
    flags: u8,
) -> Result<(), KbcError> {
    fp_width(target_type)?;
    if target_type == GPR_F32_SELECTOR {
        write_gpr_fp32(regs, rd, read_fp64(vr, ra) as f32);
    } else if target_type == 8 {
        write_fp32(vr, rd, read_fp64(vr, ra) as f32);
    } else if flags == 1 {
        write_fp64(vr, rd, f64::from(read_gpr_fp32(regs, ra)));
    } else {
        write_fp64(vr, rd, f64::from(read_fp32(vr, ra)));
    }
    Ok(())
}

fn integer_width_mask(width: u32) -> u64 {
    if width == 64 {
        u64::MAX
    } else {
        (1u64 << width) - 1
    }
}

fn sign_extend_width(value: u64, width: u32) -> i64 {
    if width == 64 {
        value as i64
    } else {
        let shift = 64 - width;
        (((value & integer_width_mask(width)) << shift) as i64) >> shift
    }
}

fn lane_width(type4: u8) -> Result<usize, KbcError> {
    match type4 {
        0 | 1 => Ok(1),
        2 | 3 => Ok(2),
        4 | 5 | 8 => Ok(4),
        6 | 7 | 9 => Ok(8),
        _ => Err(error("invalid vector element type")),
    }
}

fn vector_read_lane(vr: &[[u8; 32]; 16], register: usize, lane: usize, width: usize) -> u64 {
    let start = lane * width;
    let mut bytes = [0u8; 8];
    bytes[..width].copy_from_slice(&vr[register][start..start + width]);
    u64::from_le_bytes(bytes)
}

fn vector_write_lane(
    vr: &mut [[u8; 32]; 16],
    register: usize,
    lane: usize,
    width: usize,
    value: u64,
) {
    let start = lane * width;
    vr[register][start..start + width].copy_from_slice(&value.to_le_bytes()[..width]);
}

fn clear_vector_upper(vr: &mut [[u8; 32]; 16], register: usize, vector_bytes: usize) {
    vr[register][vector_bytes..].fill(0);
}

fn normalize_vector_signature(value_types: &[u8], vr: &mut [[u8; 32]; 16], limit: usize) {
    let mut vector_register = 0;
    for ty in value_types {
        if matches!(*ty, 8 | 9 | 0x11 | 0x15) {
            if vector_register < limit && *ty == 0x15 {
                clear_vector_upper(vr, vector_register, 16);
            }
            vector_register += 1;
        }
    }
}

fn execute_vector_binary(
    vr: &mut [[u8; 32]; 16],
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width = lane_width(type4)?;
    if opcode == 0x50 && type4 < 8 {
        return Err(error("invalid vector binary element type"));
    }
    for lane in 0..vector_bytes / width {
        if type4 == 8 {
            let a = f32::from_bits(vector_read_lane(vr, ra, lane, width) as u32);
            let b = f32::from_bits(vector_read_lane(vr, rb, lane, width) as u32);
            let result = match opcode {
                0x4D => a + b,
                0x4E => a - b,
                0x4F => a * b,
                0x50 => a / b,
                _ => unreachable!(),
            };
            vector_write_lane(vr, rd, lane, width, u64::from(result.to_bits()));
        } else if type4 == 9 {
            let a = f64::from_bits(vector_read_lane(vr, ra, lane, width));
            let b = f64::from_bits(vector_read_lane(vr, rb, lane, width));
            let result = match opcode {
                0x4D => a + b,
                0x4E => a - b,
                0x4F => a * b,
                0x50 => a / b,
                _ => unreachable!(),
            };
            vector_write_lane(vr, rd, lane, width, result.to_bits());
        } else {
            let a = vector_read_lane(vr, ra, lane, width);
            let b = vector_read_lane(vr, rb, lane, width);
            let result = match opcode {
                0x4D => a.wrapping_add(b),
                0x4E => a.wrapping_sub(b),
                0x4F => a.wrapping_mul(b),
                _ => unreachable!(),
            };
            vector_write_lane(vr, rd, lane, width, result);
        }
    }
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_sqrt(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    ra: usize,
    type4: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if !matches!(type4, 8 | 9) {
        return Err(error("vector square root requires f32 or f64"));
    }
    let width = lane_width(type4)?;
    for lane in 0..vector_bytes / width {
        let bits = vector_read_lane(vr, ra, lane, width);
        let result = if type4 == 8 {
            u64::from(f32::from_bits(bits as u32).sqrt().to_bits())
        } else {
            f64::from_bits(bits).sqrt().to_bits()
        };
        vector_write_lane(vr, rd, lane, width, result);
    }
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_fma(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    flags: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let type4 = flags >> 4;
    if !matches!(type4, 8 | 9) || flags & 0xC != 0 {
        return Err(error("invalid vector FMA type or flags"));
    }
    let width = lane_width(type4)?;
    for lane in 0..vector_bytes / width {
        let a = vector_read_lane(vr, ra, lane, width);
        let b = vector_read_lane(vr, rb, lane, width);
        let c = vector_read_lane(vr, rc, lane, width);
        let result = if type4 == 8 {
            let a = f32::from_bits(a as u32);
            let b = f32::from_bits(b as u32);
            let c = f32::from_bits(c as u32);
            match flags & 0x3 {
                0 => a.mul_add(b, c),
                1 => a.mul_add(b, -c),
                2 => (-a).mul_add(b, c),
                3 => (-a).mul_add(b, -c),
                _ => unreachable!(),
            }
            .to_bits() as u64
        } else {
            let a = f64::from_bits(a);
            let b = f64::from_bits(b);
            let c = f64::from_bits(c);
            match flags & 0x3 {
                0 => a.mul_add(b, c),
                1 => a.mul_add(b, -c),
                2 => (-a).mul_add(b, c),
                3 => (-a).mul_add(b, -c),
                _ => unreachable!(),
            }
            .to_bits()
        };
        vector_write_lane(vr, rd, lane, width, result);
    }
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_conversion(
    vr: &mut [[u8; 32]; 16],
    opcode: u8,
    rd: usize,
    ra: usize,
    type4: u8,
    flags: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if !matches!(type4, 8 | 9) || flags > 1 {
        return Err(error("invalid vector conversion type or signedness"));
    }
    let width = lane_width(type4)?;
    let signed = flags == 0;
    for lane in 0..vector_bytes / width {
        let value = vector_read_lane(vr, ra, lane, width);
        let converted = if opcode == 0x68 {
            if type4 == 8 {
                let integer = if signed {
                    (value as u32 as i32) as f32
                } else {
                    (value as u32) as f32
                };
                u64::from(integer.to_bits())
            } else {
                let integer = if signed {
                    value as i64 as f64
                } else {
                    value as f64
                };
                integer.to_bits()
            }
        } else if type4 == 8 {
            let float = f32::from_bits(value as u32);
            if signed {
                (float as i32) as u32 as u64
            } else {
                (float as u32) as u64
            }
        } else {
            let float = f64::from_bits(value);
            if signed {
                float as i64 as u64
            } else {
                float as u64
            }
        };
        vector_write_lane(vr, rd, lane, width, converted);
    }
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_dot4(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    ra: usize,
    rb: usize,
    rc: usize,
    flags: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let mode = flags & 0x3;
    let saturating = flags & 0x4 != 0;
    if mode > 2 || flags & !0x7 != 0 {
        return Err(error("invalid vdot4 flags"));
    }
    let src_a = vr[ra];
    let src_b = vr[rb];
    let src_c = vr[rc];
    let mut result = [0u8; 32];
    for lane in 0..vector_bytes / 4 {
        let base = lane * 4;
        let acc_u32 = u32::from_le_bytes(src_c[base..base + 4].try_into().expect("4-byte lane"));
        let out_u32 = match mode {
            0 | 2 => {
                let mut dot = 0i64;
                for j in 0..4 {
                    let a = if mode == 0 {
                        i64::from(src_a[base + j] as i8)
                    } else {
                        i64::from(src_a[base + j])
                    };
                    let b = i64::from(src_b[base + j] as i8);
                    dot += a * b;
                }
                let sum = i64::from(acc_u32 as i32) + dot;
                if saturating {
                    sum.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32 as u32
                } else {
                    sum as i32 as u32
                }
            }
            1 => {
                let mut dot = 0u64;
                for j in 0..4 {
                    dot += u64::from(src_a[base + j]) * u64::from(src_b[base + j]);
                }
                let sum = u64::from(acc_u32) + dot;
                if saturating {
                    sum.min(u64::from(u32::MAX)) as u32
                } else {
                    sum as u32
                }
            }
            _ => unreachable!(),
        };
        result[base..base + 4].copy_from_slice(&out_u32.to_le_bytes());
    }
    vr[rd] = result;
    Ok(())
}

fn execute_vector_average(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if type4 > 7 {
        return Err(error("vector average requires an integer element type"));
    }
    let width = lane_width(type4)?;
    let bit_width = (width * 8) as u32;
    let mask = integer_width_mask(bit_width);
    for lane in 0..vector_bytes / width {
        let a = vector_read_lane(vr, ra, lane, width);
        let b = vector_read_lane(vr, rb, lane, width);
        let result = if type4.is_multiple_of(2) {
            let sum = i128::from(sign_extend_width(a, bit_width))
                + i128::from(sign_extend_width(b, bit_width))
                + 1;
            sum.div_euclid(2) as u64 & mask
        } else {
            let sum = u128::from(a) + u128::from(b);
            ((sum >> 1) + (sum & 1)) as u64 & mask
        };
        vector_write_lane(vr, rd, lane, width, result);
    }
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_zip(
    vr: &mut [[u8; 32]; 16],
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    half: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if type4 > 9 || half > 1 {
        return Err(error("invalid vector zip type or half selector"));
    }
    let width = lane_width(type4)?;
    let lanes_per_half = 16 / width;
    let source_a = vr[ra];
    let source_b = vr[rb];
    let mut result = [0u8; 32];

    for half_index in 0..vector_bytes / 16 {
        let lane_base = half_index * lanes_per_half;
        for lane in 0..lanes_per_half / 2 {
            if opcode == 0x62 {
                let source_lane = lane_base + usize::from(half) * (lanes_per_half / 2) + lane;
                let destination_lane = lane_base + lane * 2;
                let source_a_start = source_lane * width;
                let source_b_start = source_lane * width;
                let destination_a_start = destination_lane * width;
                let destination_b_start = (destination_lane + 1) * width;
                result[destination_a_start..destination_a_start + width]
                    .copy_from_slice(&source_a[source_a_start..source_a_start + width]);
                result[destination_b_start..destination_b_start + width]
                    .copy_from_slice(&source_b[source_b_start..source_b_start + width]);
            } else {
                let source_lane = lane_base + lane * 2 + usize::from(half);
                let destination_a_lane = lane_base + lane;
                let destination_b_lane = lane_base + lanes_per_half / 2 + lane;
                let source_start = source_lane * width;
                let destination_a_start = destination_a_lane * width;
                let destination_b_start = destination_b_lane * width;
                result[destination_a_start..destination_a_start + width]
                    .copy_from_slice(&source_a[source_start..source_start + width]);
                result[destination_b_start..destination_b_start + width]
                    .copy_from_slice(&source_b[source_start..source_start + width]);
            }
        }
    }

    vr[rd] = result;
    Ok(())
}

fn execute_vector_permute(
    vr: &mut [[u8; 32]; 16],
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if opcode == 0x65 {
        if !matches!(type4, 4..=9) || flags != 0 {
            return Err(error("invalid vector permute type or flags"));
        }
        let width = lane_width(type4)?;
        let lane_count = vector_bytes / width;
        let source = vr[ra];
        let indices = vr[rb];
        let mut result = [0u8; 32];
        for lane in 0..lane_count {
            let start = lane * width;
            let mut index_bytes = [0; 8];
            index_bytes[..width].copy_from_slice(&indices[start..start + width]);
            let index = u64::from_le_bytes(index_bytes) as usize;
            if index < lane_count {
                let source_start = index * width;
                result[start..start + width]
                    .copy_from_slice(&source[source_start..source_start + width]);
            }
        }
        vr[rd] = result;
    } else {
        if type4 != 0 || flags > 1 {
            return Err(error("invalid vector byte-shuffle type or flags"));
        }
        let source = vr[ra];
        let controls = vr[rb];
        let mut result = [0u8; 32];
        for index in 0..vector_bytes {
            let control = controls[index];
            if control < 16 {
                let half_start = (index / 16) * 16;
                result[index] = source[half_start + usize::from(control)];
            }
        }
        vr[rd] = result;
    }
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn f16_to_f32(bits: u16) -> f32 {
    let sign = (u32::from(bits) & 0x8000) << 16;
    let exp = u32::from((bits >> 10) & 0x1F);
    let mant = u32::from(bits & 0x03FF);
    let f32_bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let mut m = mant;
            let mut e = 113u32;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            sign | (e << 23) | ((m & 0x03FF) << 13)
        }
    } else if exp == 0x1F {
        if mant == 0 {
            sign | 0x7F80_0000
        } else {
            sign | 0x7FC0_0000 | (mant << 13)
        }
    } else {
        sign | ((exp + 112) << 23) | (mant << 13)
    };
    f32::from_bits(f32_bits)
}

fn f32_to_f16_rne(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let mant = bits & 0x007F_FFFF;
    if exp == 0xFF {
        return if mant == 0 {
            sign | 0x7C00
        } else {
            sign | 0x7E00 | ((mant >> 13) as u16)
        };
    }
    if exp == 0 {
        return sign;
    }
    let h_exp = exp - 112;
    if h_exp >= 31 {
        return sign | 0x7C00;
    }
    if h_exp <= 0 {
        if h_exp < -10 {
            return sign;
        }
        let sig = mant | 0x0080_0000;
        let shift = (14 - h_exp) as u32;
        let half = 1u32 << (shift - 1);
        let mask = (1u32 << shift) - 1;
        let rem = sig & mask;
        let q = sig >> shift;
        let round_up = rem > half || (rem == half && (q & 1) != 0);
        return sign | ((q + u32::from(round_up)) as u16);
    }
    let rem = mant & 0x1FFF;
    let q = mant >> 13;
    let round_up = rem > 0x1000 || (rem == 0x1000 && (q & 1) != 0);
    let rounded = ((h_exp as u32) << 10) + q + u32::from(round_up);
    sign | (rounded as u16)
}

fn bf16_to_f32(bits: u16) -> f32 {
    let mut f32_bits = u32::from(bits) << 16;
    if (bits & 0x7F80) == 0x7F80 && (bits & 0x007F) != 0 {
        f32_bits |= 0x0040_0000;
    }
    f32::from_bits(f32_bits)
}

fn f32_to_bf16_rne(value: f32) -> u16 {
    let bits = value.to_bits();
    if value.is_nan() {
        return ((bits >> 16) as u16) | 0x0040;
    }
    let rounding_bias = 0x7FFF + ((bits >> 16) & 1);
    (bits.wrapping_add(rounding_bias) >> 16) as u16
}

fn execute_vector_widen_narrow(
    vr: &mut [[u8; 32]; 16],
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if opcode == 0x6A {
        if !matches!(type4, 0..=5 | 8 | 0xA | 0xB) || flags > 1 || rb != 0 {
            return Err(error("invalid vector widening type or flags"));
        }
        let source_width = if matches!(type4, 0xA | 0xB) {
            2
        } else {
            lane_width(type4)?
        };
        let destination_width = source_width * 2;
        let source_lane_count = vector_bytes / source_width;
        let selected_half = usize::from(flags & 1);
        let mut result = [0u8; 32];
        for lane in 0..source_lane_count / 2 {
            let source_lane = selected_half * (source_lane_count / 2) + lane;
            let value = vector_read_lane(vr, ra, source_lane, source_width);
            let widened = match type4 {
                8 => (f32::from_bits(value as u32) as f64).to_bits(),
                0xA => u64::from(f16_to_f32(value as u16).to_bits()),
                0xB => u64::from(bf16_to_f32(value as u16).to_bits()),
                _ if type4.is_multiple_of(2) => {
                    sign_extend_width(value, (source_width * 8) as u32) as u64
                }
                _ => value,
            };
            let start = lane * destination_width;
            result[start..start + destination_width]
                .copy_from_slice(&widened.to_le_bytes()[..destination_width]);
        }
        vr[rd] = result;
    } else {
        if !matches!(type4, 2..=9) || flags > 1 || (type4 == 9 && flags != 0) {
            return Err(error("invalid vector narrowing type or flags"));
        }
        let source_width = lane_width(type4)?;
        let destination_width = source_width / 2;
        let source_lane_count = vector_bytes / source_width;
        let source_a = vr[ra];
        let source_b = vr[rb];
        let mut result = [0u8; 32];
        for lane in 0..source_lane_count {
            for (source, output_lane) in [(&source_a, lane), (&source_b, source_lane_count + lane)]
            {
                let source_start = lane * source_width;
                let source_value = u64::from_le_bytes({
                    let mut bytes = [0; 8];
                    bytes[..source_width]
                        .copy_from_slice(&source[source_start..source_start + source_width]);
                    bytes
                });
                let narrowed = match type4 {
                    8 if flags == 0 => {
                        u64::from(f32_to_f16_rne(f32::from_bits(source_value as u32)))
                    }
                    8 => u64::from(f32_to_bf16_rne(f32::from_bits(source_value as u32))),
                    9 => u64::from((f64::from_bits(source_value) as f32).to_bits()),
                    _ => narrow_integer_lane(
                        source_value,
                        source_width,
                        destination_width,
                        type4.is_multiple_of(2),
                        flags == 1,
                    ),
                };
                let output_start = output_lane * destination_width;
                result[output_start..output_start + destination_width]
                    .copy_from_slice(&narrowed.to_le_bytes()[..destination_width]);
            }
        }
        vr[rd] = result;
    }
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_extmul(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if type4 > 5 || flags > 1 {
        return Err(error("invalid vector extended-multiply type or flags"));
    }

    let source_width = match type4 {
        0 | 1 => 1,
        2 | 3 => 2,
        4 | 5 => 4,
        _ => unreachable!(),
    };
    let source_lanes = vector_bytes / source_width;
    let half_lanes = source_lanes / 2;
    let source_start = usize::from(flags) * half_lanes;
    let signed = type4.is_multiple_of(2);
    let source_a = vr[ra];
    let source_b = vr[rb];
    let mut result = [0u8; 32];

    for lane in 0..half_lanes {
        let source_offset = (source_start + lane) * source_width;
        let mut a_bytes = [0; 8];
        let mut b_bytes = [0; 8];
        a_bytes[..source_width]
            .copy_from_slice(&source_a[source_offset..source_offset + source_width]);
        b_bytes[..source_width]
            .copy_from_slice(&source_b[source_offset..source_offset + source_width]);
        let a = u64::from_le_bytes(a_bytes);
        let b = u64::from_le_bytes(b_bytes);
        let product = if signed {
            let a = sign_extend_width(a, (source_width * 8) as u32);
            let b = sign_extend_width(b, (source_width * 8) as u32);
            (a * b) as u64
        } else {
            a * b
        };
        let start = lane * source_width * 2;
        result[start..start + source_width * 2]
            .copy_from_slice(&product.to_le_bytes()[..source_width * 2]);
    }

    vr[rd] = result;
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_q15(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    ra: usize,
    rb: usize,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let mut result = [0u8; 32];
    for lane in 0..vector_bytes / 2 {
        let a = vector_read_lane(vr, ra, lane, 2) as u16 as i16;
        let b = vector_read_lane(vr, rb, lane, 2) as u16 as i16;
        let rounded = (i32::from(a) * i32::from(b) + 0x4000) >> 15;
        let saturated = rounded.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        let start = lane * 2;
        result[start..start + 2].copy_from_slice(&saturated.to_le_bytes());
    }
    vr[rd] = result;
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_dot2_i16(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    ra: usize,
    rb: usize,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let mut result = [0u8; 32];
    for lane in 0..vector_bytes / 4 {
        let source_lane = lane * 2;
        let a0 = vector_read_lane(vr, ra, source_lane, 2) as u16 as i16;
        let a1 = vector_read_lane(vr, ra, source_lane + 1, 2) as u16 as i16;
        let b0 = vector_read_lane(vr, rb, source_lane, 2) as u16 as i16;
        let b1 = vector_read_lane(vr, rb, source_lane + 1, 2) as u16 as i16;
        let sum = (i32::from(a0) * i32::from(b0)).wrapping_add(i32::from(a1) * i32::from(b1));
        let start = lane * 4;
        result[start..start + 4].copy_from_slice(&sum.to_le_bytes());
    }
    vr[rd] = result;
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_extadd_pair(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    ra: usize,
    type4: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if type4 > 3 {
        return Err(error("invalid pairwise extended-add type"));
    }

    let source_width = if type4 < 2 { 1 } else { 2 };
    let result_width = source_width * 2;
    let signed = type4 & 1 == 0;
    let source = vr[ra];
    let mut result = [0u8; 32];

    for output_lane in 0..vector_bytes / result_width {
        let source_lane = output_lane * 2;
        let a_start = source_lane * source_width;
        let b_start = a_start + source_width;
        let mut a_bytes = [0; 8];
        let mut b_bytes = [0; 8];
        a_bytes[..source_width].copy_from_slice(&source[a_start..a_start + source_width]);
        b_bytes[..source_width].copy_from_slice(&source[b_start..b_start + source_width]);
        let a = u64::from_le_bytes(a_bytes);
        let b = u64::from_le_bytes(b_bytes);
        let sum = if signed {
            sign_extend_width(a, (source_width * 8) as u32)
                + sign_extend_width(b, (source_width * 8) as u32)
        } else {
            (a + b) as i64
        };
        let start = output_lane * result_width;
        result[start..start + result_width]
            .copy_from_slice(&(sum as u64).to_le_bytes()[..result_width]);
    }

    vr[rd] = result;
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn narrow_integer_lane(
    value: u64,
    source_width: usize,
    destination_width: usize,
    signed: bool,
    saturating: bool,
) -> u64 {
    let source_bits = (source_width * 8) as u32;
    let destination_bits = (destination_width * 8) as u32;
    let destination_mask = integer_width_mask(destination_bits);
    if !saturating {
        return value & destination_mask;
    }
    if signed {
        let value = sign_extend_width(value, source_bits);
        let min = -(1i64 << (destination_bits - 1));
        let max = (1i64 << (destination_bits - 1)) - 1;
        value.clamp(min, max) as u64 & destination_mask
    } else {
        value.min(destination_mask)
    }
}

fn execute_vector_reduce(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    ra: usize,
    type4: u8,
    operation: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if type4 > 9 || operation > 5 || (operation >= 3 && type4 >= 8) {
        return Err(error("invalid vector reduction type or operation"));
    }

    let width = lane_width(type4)?;
    let bit_width = (width * 8) as u32;
    let mask = integer_width_mask(bit_width);
    let mut result = vector_read_lane(vr, ra, 0, width);
    for lane in 1..vector_bytes / width {
        let value = vector_read_lane(vr, ra, lane, width);
        result = match operation {
            0 if type4 == 8 => {
                u64::from((f32::from_bits(result as u32) + f32::from_bits(value as u32)).to_bits())
            }
            0 if type4 == 9 => (f64::from_bits(result) + f64::from_bits(value)).to_bits(),
            0 => result.wrapping_add(value) & mask,
            1 | 2 if type4 == 8 => {
                let a = f32::from_bits(result as u32);
                let b = f32::from_bits(value as u32);
                u64::from(
                    if operation == 1 {
                        fp_min32(a, b)
                    } else {
                        fp_max32(a, b)
                    }
                    .to_bits(),
                )
            }
            1 | 2 if type4 == 9 => {
                let a = f64::from_bits(result);
                let b = f64::from_bits(value);
                if operation == 1 {
                    fp_min64(a, b)
                } else {
                    fp_max64(a, b)
                }
                .to_bits()
            }
            1 | 2 => {
                let signed = type4.is_multiple_of(2);
                let choose_a = if signed {
                    let a = sign_extend_width(result, bit_width);
                    let b = sign_extend_width(value, bit_width);
                    if operation == 1 { a <= b } else { a >= b }
                } else if operation == 1 {
                    result <= value
                } else {
                    result >= value
                };
                if choose_a { result } else { value }
            }
            3 => result & value,
            4 => result | value,
            5 => result ^ value,
            _ => unreachable!(),
        };
    }
    vector_write_lane(vr, rd, 0, width, result);
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_popcnt(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    ra: usize,
    type4: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    if type4 > 7 {
        return Err(error("invalid vector population-count type"));
    }
    let width = lane_width(type4)?;
    for lane in 0..vector_bytes / width {
        let count = vector_read_lane(vr, ra, lane, width).count_ones() as u64;
        vector_write_lane(vr, rd, lane, width, count);
    }
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_sign(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    ra: usize,
    type4: u8,
    negate: bool,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width = lane_width(type4)?;
    for lane in 0..vector_bytes / width {
        let bits = vector_read_lane(vr, ra, lane, width);
        let result = match type4 {
            8 => {
                let value = f32::from_bits(bits as u32);
                u64::from(if negate { -value } else { value.abs() }.to_bits())
            }
            9 => {
                let value = f64::from_bits(bits);
                if negate { -value } else { value.abs() }.to_bits()
            }
            _ => {
                let mask = integer_width_mask((width * 8) as u32);
                if negate {
                    (0u64.wrapping_sub(bits)) & mask
                } else if type4.is_multiple_of(2) {
                    sign_extend_width(bits, (width * 8) as u32).wrapping_abs() as u64 & mask
                } else {
                    bits
                }
            }
        };
        vector_write_lane(vr, rd, lane, width, result);
    }
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

#[derive(Clone, Copy)]
enum VectorShiftCount {
    Uniform(u64),
    PerLane(usize),
}

fn execute_vector_shift(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    ra: usize,
    type4: u8,
    operation: u8,
    count_source: VectorShiftCount,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width = lane_width(type4)?;
    let bits_per_lane = (width * 8) as u32;
    for lane in 0..vector_bytes / width {
        let value = vector_read_lane(vr, ra, lane, width);
        let count = (match count_source {
            VectorShiftCount::Uniform(count) => count,
            VectorShiftCount::PerLane(register) => vector_read_lane(vr, register, lane, width),
        }) as u32
            & (bits_per_lane - 1);
        let mask = integer_width_mask(bits_per_lane);
        let result = match operation & 0x3 {
            0 => value.wrapping_shl(count) & mask,
            1 => value >> count,
            2 => (sign_extend_width(value, bits_per_lane) >> count) as u64 & mask,
            _ => unreachable!(),
        };
        vector_write_lane(vr, rd, lane, width, result);
    }
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_minmax(
    vr: &mut [[u8; 32]; 16],
    opcode: u8,
    rd: usize,
    ra: usize,
    rb: usize,
    type4: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width = lane_width(type4)?;
    for lane in 0..vector_bytes / width {
        let a = vector_read_lane(vr, ra, lane, width);
        let b = vector_read_lane(vr, rb, lane, width);
        let result = match type4 {
            8 => {
                let a = f32::from_bits(a as u32);
                let b = f32::from_bits(b as u32);
                u64::from(
                    if opcode == 0x55 {
                        fp_min32(a, b)
                    } else {
                        fp_max32(a, b)
                    }
                    .to_bits(),
                )
            }
            9 => {
                let a = f64::from_bits(a);
                let b = f64::from_bits(b);
                if opcode == 0x55 {
                    fp_min64(a, b)
                } else {
                    fp_max64(a, b)
                }
                .to_bits()
            }
            _ => {
                let mask = integer_width_mask((width * 8) as u32);
                let signed = type4.is_multiple_of(2);
                let choose_a = if signed {
                    let a = sign_extend_width(a, (width * 8) as u32);
                    let b = sign_extend_width(b, (width * 8) as u32);
                    if opcode == 0x55 { a <= b } else { a >= b }
                } else if opcode == 0x55 {
                    a <= b
                } else {
                    a >= b
                };
                if choose_a { a & mask } else { b & mask }
            }
        };
        vector_write_lane(vr, rd, lane, width, result);
    }
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_round(
    vr: &mut [[u8; 32]; 16],
    rd: usize,
    ra: usize,
    type4: u8,
    mode: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width = lane_width(type4)?;
    for lane in 0..vector_bytes / width {
        let bits = vector_read_lane(vr, ra, lane, width);
        let result = match type4 {
            8 => u64::from(round_float32(f32::from_bits(bits as u32), mode).to_bits()),
            9 => round_float64(f64::from_bits(bits), mode).to_bits(),
            _ => return Err(error("vector floating-point rounding requires f32 or f64")),
        };
        vector_write_lane(vr, rd, lane, width, result);
    }
    clear_vector_upper(vr, rd, vector_bytes);
    Ok(())
}

fn execute_vector_compare(
    vr: &mut [[u8; 32]; 16],
    ra: usize,
    rb: usize,
    type4: u8,
    flags: u8,
    vector_bytes: usize,
) -> Result<(), KbcError> {
    let width = lane_width(type4)?;
    let condition = flags & 0xF;
    let combine = (flags >> 4) & 0x3;
    let valid_condition = if type4 >= 8 {
        condition <= 5
    } else {
        condition <= 9
    };
    if !valid_condition || flags >> 6 != 0 {
        return Err(error("invalid vector comparison condition"));
    }

    for lane in 0..vector_bytes / width {
        let a = vector_read_lane(vr, ra, lane, width);
        let b = vector_read_lane(vr, rb, lane, width);
        let matched = if type4 == 8 {
            compare_float(
                f32::from_bits(a as u32) as f64,
                f32::from_bits(b as u32) as f64,
                condition,
            )
        } else if type4 == 9 {
            compare_float(f64::from_bits(a), f64::from_bits(b), condition)
        } else if type4.is_multiple_of(2) {
            compare_int(
                sign_extend_width(a, (width * 8) as u32) as u64,
                sign_extend_width(b, (width * 8) as u32) as u64,
                condition,
            )?
        } else {
            compare_int(a, b, condition)?
        };
        let start = lane * width;
        let previous = vr[14][start] != 0;
        let active = match combine {
            0 => matched,
            1 => previous && matched,
            2 => previous || matched,
            3 => previous ^ matched,
            _ => unreachable!(),
        };
        vr[14][start..start + width].fill(if active { u8::MAX } else { 0 });
    }
    clear_vector_upper(vr, 14, vector_bytes);
    Ok(())
}

fn compare_float(a: f64, b: f64, condition: u8) -> bool {
    match condition {
        0 => a == b,
        1 => a != b,
        2 => a < b,
        3 => a >= b,
        4 => a <= b,
        5 => a > b,
        _ => unreachable!("verified floating-point comparison condition"),
    }
}

#[allow(clippy::too_many_arguments)]
fn verify_code(
    code: &[u32],
    functions: &[Function],
    signatures: &[Signature],
    rodata: &[u8],
    global_size: usize,
    tls_size: usize,
    imports_count: usize,
    tags_count: usize,
) -> Result<(), KbcError> {
    for (function_index, function) in functions.iter().enumerate() {
        let start = function.code_word_offset;
        let end = start + function.instruction_count;
        let body = &code[start..end];
        for (pc, word) in body.iter().copied().enumerate() {
            let raw_opcode = (word >> 24) as u8;
            let (opcode, vector_bytes) =
                decode_vector_opcode(raw_opcode).unwrap_or((raw_opcode, 32));
            let rd = ((word >> 20) & 0xF) as usize;
            let ra = ((word >> 16) & 0xF) as usize;
            let rb = ((word >> 12) & 0xF) as usize;
            let type4 = ((word >> 8) & 0xF) as u8;
            let flags = (word & 0xFF) as u8;

            match opcode {
                0x00 | 0x0A => {
                    if word & 0x00FF_FFFF != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: unused bits must be zero"
                        )));
                    }
                }
                0x01 => {
                    if rd != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: trap rd must be zero"
                        )));
                    }
                }
                0x02 => {
                    let offset = sign_extend(word & 0x00FF_FFFF, 24);
                    check_target(function, pc, offset, function_index)?;
                }
                0x03 => {
                    if word & 0xF > 9 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid condition"
                        )));
                    }
                    check_gpr_register(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_target(
                        function,
                        pc,
                        sign_extend((word >> 4) & 0xFFF, 12),
                        function_index,
                    )?;
                }
                0x06 => {
                    let condition = (word & 0xF) as u8;
                    if condition & 0x7 > 5 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid floating-point branch condition"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_target(
                        function,
                        pc,
                        sign_extend((word >> 4) & 0xFFF, 12),
                        function_index,
                    )?;
                }
                0x76 => {
                    if word & 0xF > 9 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid trap.cond condition"
                        )));
                    }
                    check_gpr_register(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                0x04 | 0x05 => {
                    check_gpr_register(rd, pc)?;
                    check_target(
                        function,
                        pc,
                        sign_extend(word & 0x000F_FFFF, 20),
                        function_index,
                    )?;
                }
                0x07 | 0x0E => {
                    let target = (word & 0x00FF_FFFF) as usize;
                    let callee = functions.get(target).ok_or_else(|| {
                        error(format!(
                            "function {function_index}, instruction {pc}: call target is out of bounds"
                        ))
                    })?;
                    let callee_signature = &signatures[callee.signature_index];
                    validate_callable_signature(
                        callee_signature,
                        opcode == 0x0E,
                        function_index,
                        pc,
                    )?;
                    if opcode == 0x0E {
                        let caller_signature = &signatures[function.signature_index];
                        validate_register_only_signature(caller_signature, function_index, pc)?;
                        if caller_signature.return_types != callee_signature.return_types {
                            return Err(error(format!(
                                "function {function_index}, instruction {pc}: tail-call return signature mismatch"
                            )));
                        }
                    }
                }
                0x09 => {
                    if (word & 0x00FF_FFFF) as usize >= imports_count {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: foreign import index is out of bounds"
                        )));
                    }
                }
                0x08 => {
                    check_gpr_register(ra, pc)?;
                    match rd {
                        0 => {
                            if word & 0xFFFF != 0 {
                                return Err(error(format!(
                                    "function {function_index}, instruction {pc}: invalid indirect call encoding"
                                )));
                            }
                        }
                        1 => {
                            let expected_index = (word & 0xFFFF) as usize;
                            let expected = signatures.get(expected_index).ok_or_else(|| {
                                error(format!(
                                    "function {function_index}, instruction {pc}: typed indirect call signature is out of bounds"
                                ))
                            })?;
                            validate_callable_signature(expected, false, function_index, pc)?;
                        }
                        _ => {
                            return Err(error(format!(
                                "function {function_index}, instruction {pc}: invalid indirect call encoding"
                            )));
                        }
                    }
                }
                0x0F => {
                    if ra == 15 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid indirect tail-call encoding"
                        )));
                    }
                    check_gpr_register(ra, pc)?;
                    let caller_signature = &signatures[function.signature_index];
                    validate_register_only_signature(caller_signature, function_index, pc)?;
                    match rd {
                        0 => {
                            if word & 0xFFFF != 0 {
                                return Err(error(format!(
                                    "function {function_index}, instruction {pc}: invalid indirect tail-call encoding"
                                )));
                            }
                        }
                        1 => {
                            let expected_index = (word & 0xFFFF) as usize;
                            let expected = signatures.get(expected_index).ok_or_else(|| {
                                error(format!(
                                    "function {function_index}, instruction {pc}: typed indirect tail-call signature is out of bounds"
                                ))
                            })?;
                            validate_callable_signature(expected, true, function_index, pc)?;
                            if caller_signature.return_types != expected.return_types {
                                return Err(error(format!(
                                    "function {function_index}, instruction {pc}: typed indirect tail-call return signature mismatch"
                                )));
                            }
                        }
                        _ => {
                            return Err(error(format!(
                                "function {function_index}, instruction {pc}: invalid indirect tail-call encoding"
                            )));
                        }
                    }
                }
                0x0B => {
                    if !matches!(type4, 0 | I32_SELECTOR) || flags & 0xF0 != 0 || flags & 0x0F > 9 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid set.cond encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                0x0C => {
                    if flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid select encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                    check_gpr_register(type4 as usize, pc)?;
                }
                0x0D => {
                    check_gpr_register(rd, pc)?;
                    let offset = (word & 0x000F_FFFF) as usize;
                    if !offset.is_multiple_of(4)
                        || offset.checked_add(8).is_none_or(|end| end > rodata.len())
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: branch table descriptor is out of bounds or misaligned"
                        )));
                    }
                    let entry_count = read_u32(rodata, offset)? as usize;
                    let descriptor_size = entry_count
                        .checked_mul(4)
                        .and_then(|entries_size| entries_size.checked_add(8))
                        .ok_or_else(|| error("branch table descriptor size overflows"))?;
                    if offset
                        .checked_add(descriptor_size)
                        .is_none_or(|end| end > rodata.len())
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: branch table entries are out of bounds"
                        )));
                    }
                    for entry_index in 0..=entry_count {
                        let target_offset = offset + 4 + entry_index * 4;
                        let target = read_u32(rodata, target_offset)? as usize;
                        if target >= function.instruction_count {
                            return Err(error(format!(
                                "function {function_index}, instruction {pc}: branch table target is out of bounds"
                            )));
                        }
                    }
                }
                0x10 => {
                    if rb != 0 || type4 != 0 || flags != 0 {
                        return Err(error(format!("instruction {pc}: invalid mov encoding")));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                0x2C..=0x2F => {
                    if word & 0xF != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector memory encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                }
                0x31 | 0x32 => {
                    if word & 0xF > 9 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid masked vector memory type"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                }
                0x33 => {
                    let order = flags & 0x7;
                    if rb != 0 || !matches!(order, 0 | 1 | 4) || type4 != 0 || flags >> 5 != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid atomic.load encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                }
                0x34 => {
                    let order = flags & 0x7;
                    if rd != 0 || type4 != 0 || !matches!(order, 0 | 2 | 4) || flags >> 5 != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid atomic.store encoding"
                        )));
                    }
                    check_memory_base_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                0x35 => {
                    if !matches!(flags & 0x7, 0..=4) || flags >> 5 != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid atomic.cas encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                    check_gpr_register(type4 as usize, pc)?;
                }
                0x36 => {
                    if type4 != 0 || !matches!(flags & 0x7, 0..=4) || flags >> 5 > 5 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid atomic.rmw encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                0x37 => {
                    if rd != 0 || ra != 0 || rb != 0 || type4 != 0 || !matches!(flags, 1..=4) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid atomic.fence encoding"
                        )));
                    }
                }
                0x30 => {
                    let offset = (word & 0x000F_FFFF) as usize;
                    if !offset.is_multiple_of(vector_bytes)
                        || offset
                            .checked_add(vector_bytes)
                            .is_none_or(|end| end > rodata.len())
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: vector constant is out of bounds or misaligned"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                }
                0x11 => {
                    if !matches!(word & 0xF, 0 | 4) {
                        return Err(error(format!("instruction {pc}: invalid addi encoding")));
                    }
                    if rd == 15 || ra == 15 {
                        if word & 0xF != 0
                            || rd != 15
                            || ra != 15
                            || sign_extend((word >> 4) & 0xFFF, 12) % 8 != 0
                        {
                            return Err(error(format!(
                                "instruction {pc}: stack pointer may only be adjusted by aligned addi sp, sp"
                            )));
                        }
                    } else {
                        check_gpr_destination(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                    }
                }
                0x12..=0x16 | 0x17..=0x1D | 0x1F..=0x21 => {
                    if !matches!(type4, 0 | I32_SELECTOR) || flags != 0 {
                        return Err(error(format!(
                            "instruction {pc}: invalid scalar integer encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                0x1E => {
                    if rb != 0 || !matches!(type4, 0 | I32_SELECTOR) || flags != 0 {
                        return Err(error(format!("instruction {pc}: invalid not encoding")));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                0x22 => {
                    if !matches!(word & 0xF, 0 | 4) {
                        return Err(error(format!("instruction {pc}: invalid shli encoding")));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                0x23 => {
                    if !matches!(word & 0xF, 0 | 1 | 4 | 5) {
                        return Err(error(format!("instruction {pc}: invalid shri encoding")));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                0x24 => {
                    if !matches!(word & 0xF, 0 | 1 | 2 | 4 | 5 | 6) {
                        return Err(error(format!(
                            "instruction {pc}: invalid immediate ALU encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                0x25 => {
                    if rb != 0 || !matches!(type4, 0 | I32_SELECTOR) || flags > 2 {
                        return Err(error(format!(
                            "instruction {pc}: invalid bit-count encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                0x26 => {
                    if rb != 0 || type4 > 5 || flags > 1 {
                        return Err(error(format!(
                            "instruction {pc}: invalid extension encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                0x27 => {
                    let width_type_valid = matches!(type4, 4 | 6 | 8 | 9);
                    if rb != 0 || flags > 1 || !width_type_valid {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid bitcast encoding"
                        )));
                    }
                    if flags == 0 {
                        check_vr_register(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                    } else {
                        check_gpr_register(rd, pc)?;
                        check_vr_register(ra, pc)?;
                    }
                }
                0x28 | 0x29 => {
                    if (word & 0xF) > 7 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid scalar memory type"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                }
                0x2A => {
                    let offset = (word & 0x000F_FFFF) as usize;
                    if !offset.is_multiple_of(8)
                        || offset.checked_add(8).is_none_or(|end| end > rodata.len())
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: constant is out of bounds or misaligned"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                }
                0x2B => {
                    if (word & 0xF) != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid lea encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                }
                0x38..=0x3B => {
                    if !matches!(type4, 8 | 9 | GPR_F32_SELECTOR) || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid scalar FP binary encoding"
                        )));
                    }
                    if type4 == GPR_F32_SELECTOR {
                        check_gpr_register(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                        check_gpr_register(rb, pc)?;
                    } else {
                        check_vr_register(rd, pc)?;
                        check_vr_register(ra, pc)?;
                        check_vr_register(rb, pc)?;
                    }
                }
                0x3C => {
                    if flags & 0x0C != 0 || !matches!(flags >> 4, 8 | 9 | GPR_F32_SELECTOR) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid fma encoding"
                        )));
                    }
                    if flags >> 4 == GPR_F32_SELECTOR {
                        check_gpr_register(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                        check_gpr_register(rb, pc)?;
                        check_gpr_register(type4 as usize, pc)?;
                    } else {
                        check_vr_register(rd, pc)?;
                        check_vr_register(ra, pc)?;
                        check_vr_register(rb, pc)?;
                        check_vr_register(type4 as usize, pc)?;
                    }
                }
                0x3D | 0x3E | 0x42 => {
                    let valid_flags = match opcode {
                        0x3D => flags == 0,
                        0x3E => flags <= 1,
                        0x42 => flags <= 3,
                        _ => unreachable!(),
                    };
                    if rb != 0 || !valid_flags || !matches!(type4, 8 | 9 | GPR_F32_SELECTOR) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid scalar FP unary encoding"
                        )));
                    }
                    if type4 == GPR_F32_SELECTOR {
                        check_gpr_register(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                    } else {
                        check_vr_register(rd, pc)?;
                        check_vr_register(ra, pc)?;
                    }
                }
                0x3F..=0x41 => {
                    if !matches!(type4, 8 | 9 | GPR_F32_SELECTOR) || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid scalar FP binary encoding"
                        )));
                    }
                    if type4 == GPR_F32_SELECTOR {
                        check_gpr_register(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                        check_gpr_register(rb, pc)?;
                    } else {
                        check_vr_register(rd, pc)?;
                        check_vr_register(ra, pc)?;
                        check_vr_register(rb, pc)?;
                    }
                }
                0x43 => {
                    if !matches!(type4, 8 | 9 | GPR_F32_SELECTOR) || flags & 0xF0 != 0 || flags > 5
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid fset.cond encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    if type4 == GPR_F32_SELECTOR {
                        check_gpr_register(ra, pc)?;
                        check_gpr_register(rb, pc)?;
                    } else {
                        check_vr_register(ra, pc)?;
                        check_vr_register(rb, pc)?;
                    }
                }
                0x44 => {
                    if flags & 0x0F != 0 || !matches!(flags >> 4, 8 | 9 | GPR_F32_SELECTOR) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid fselect encoding"
                        )));
                    }
                    if flags >> 4 == GPR_F32_SELECTOR {
                        check_gpr_register(rd, pc)?;
                        check_gpr_register(ra, pc)?;
                        check_gpr_register(rb, pc)?;
                    } else {
                        check_vr_register(rd, pc)?;
                        check_vr_register(ra, pc)?;
                        check_vr_register(rb, pc)?;
                    }
                    check_gpr_register(type4 as usize, pc)?;
                }
                0x45 | 0x46 => {
                    if !matches!(type4, 8 | 9 | GPR_F32_SELECTOR) || flags > 7 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid scalar FP conversion encoding"
                        )));
                    }
                    if opcode == 0x45 {
                        if type4 == GPR_F32_SELECTOR {
                            check_gpr_register(rd, pc)?;
                        } else {
                            check_vr_register(rd, pc)?;
                        }
                        check_gpr_register(ra, pc)?;
                    } else {
                        check_gpr_destination(rd, pc)?;
                        if type4 == GPR_F32_SELECTOR {
                            check_gpr_register(ra, pc)?;
                        } else {
                            check_vr_register(ra, pc)?;
                        }
                    }
                }
                0x47 => {
                    if rb != 0
                        || !matches!(type4, 8 | 9 | GPR_F32_SELECTOR)
                        || (type4 == 9 && flags > 1)
                        || (type4 != 9 && flags != 0)
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid cvt.f2f encoding"
                        )));
                    }
                    match (type4, flags) {
                        (GPR_F32_SELECTOR, 0) => {
                            check_gpr_register(rd, pc)?;
                            check_vr_register(ra, pc)?;
                        }
                        (9, 1) => {
                            check_vr_register(rd, pc)?;
                            check_gpr_register(ra, pc)?;
                        }
                        _ => {
                            check_vr_register(rd, pc)?;
                            check_vr_register(ra, pc)?;
                        }
                    }
                }
                0x48 => {
                    if rd != 0 || (word & 0xF) != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid prefetch encoding"
                        )));
                    }
                    check_memory_base_register(ra, pc)?;
                }
                0x49 => {
                    if !matches!(type4, 4..=7) || rb != 0 || flags != 0 {
                        return Err(error(format!("instruction {pc}: invalid bswap encoding")));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                }
                0x4C => {
                    if rb != 0 || type4 != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vmov encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                0x4D | 0x4E | 0x4F | 0x55 | 0x56 => {
                    if type4 > 9 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector arithmetic encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                0x50 => {
                    if !matches!(type4, 8 | 9) || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector divide encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                0x51 => {
                    if !matches!(flags >> 4, 8 | 9) || flags & 0xC != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector FMA encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                    check_vr_register(type4 as usize, pc)?;
                }
                0x52 => {
                    if !matches!(type4, 8 | 9) || rb != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector square-root encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                0x53 => {
                    if type4 > 9 || flags > 1 || rb != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector sign-operation encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                0x54 => {
                    if type4 != 0 || flags > 3 || (flags == 3 && rb != 0) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector bitwise encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    if flags != 3 {
                        check_vr_register(rb, pc)?;
                    }
                }
                0x57 => {
                    if !matches!(type4, 8 | 9) || rb != 0 || flags & !0x3 != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector rounding encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                0x58 | 0x59 => {
                    let valid_type = if opcode == 0x58 {
                        type4 <= 7
                    } else {
                        (4..=7).contains(&type4)
                    };
                    if !valid_type || flags > 2 || (flags == 2 && !type4.is_multiple_of(2)) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector shift encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    if opcode == 0x58 {
                        check_gpr_register(rb, pc)?;
                    } else {
                        check_vr_register(rb, pc)?;
                    }
                }
                0x5A => {
                    let condition = flags & 0xF;
                    if rd != 14
                        || type4 > 9
                        || flags >> 6 != 0
                        || (type4 >= 8 && condition > 5)
                        || (type4 < 8 && condition > 9)
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector compare encoding"
                        )));
                    }
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                0x5B => {
                    if rd != 14 || rb != 0 || type4 > 9 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector tail-mask encoding"
                        )));
                    }
                    check_gpr_register(ra, pc)?;
                }
                0x5C => {
                    let valid = match flags {
                        0..=2 => rd == 14 && ra == 14 && type4 <= 9,
                        3 => rd == 14 && ra == 14 && rb == 0 && type4 == 0,
                        4 => rd == 14 && ra == 0 && type4 <= 9,
                        _ => false,
                    };
                    if !valid {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector mask operation"
                        )));
                    }
                    if flags != 3 {
                        check_gpr_register(rb, pc)?;
                    }
                }
                0x5D => {
                    if ra != 0 || rb != 0 || type4 > 9 || flags > 2 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector mask test encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                }
                0x5E => {
                    if type4 > 9 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vselect encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                0x5F => {
                    let lane = (flags & 0x1F) as usize;
                    if rb != 0
                        || type4 > 9
                        || flags & 0x60 != 0
                        || (flags & 0x80 == 0 && flags != 0)
                    {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector broadcast encoding"
                        )));
                    }
                    let width = lane_width(type4)?;
                    if flags & 0x80 != 0 && lane >= vector_bytes / width {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: broadcast lane is out of range"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    if flags & 0x80 == 0 {
                        check_gpr_register(ra, pc)?;
                    } else {
                        check_vr_register(ra, pc)?;
                    }
                }
                0x60 => {
                    let lane = (flags & 0x1F) as usize;
                    if type4 > 9 || flags & 0x60 != 0 || rb != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector extract encoding"
                        )));
                    }
                    if lane >= vector_bytes / lane_width(type4)? {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: extract lane is out of range"
                        )));
                    }
                    if flags & 0x80 == 0 {
                        check_gpr_destination(rd, pc)?;
                    } else {
                        check_vr_register(rd, pc)?;
                    }
                    check_vr_register(ra, pc)?;
                }
                0x61 => {
                    let lane = (flags & 0x1F) as usize;
                    if type4 > 9 || flags & 0x60 != 0 || lane >= vector_bytes / lane_width(type4)? {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector insert encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    if flags & 0x80 == 0 {
                        check_gpr_register(rb, pc)?;
                    } else {
                        check_vr_register(rb, pc)?;
                    }
                }
                0x64 => {
                    if type4 > 9 || rb != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector reverse encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                0x62 | 0x63 => {
                    if type4 > 9 || flags > 1 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector zip encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                0x65 => {
                    if !matches!(type4, 4..=9) || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector permute encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                0x66 => {
                    if type4 != 0 || flags > 1 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector byte-shuffle encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                0x67 => {
                    if type4 > 9 || flags > 5 || rb != 0 || (flags >= 3 && type4 >= 8) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector reduction encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                0x68 | 0x69 => {
                    if !matches!(type4, 8 | 9) || flags > 1 || rb != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector conversion encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                0x6A => {
                    if !matches!(type4, 0..=5 | 8 | 0xA | 0xB) || flags > 1 || rb != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector widening encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                0x6B => {
                    if !matches!(type4, 2..=9) || flags > 1 || (type4 == 9 && flags != 0) {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector narrowing encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                0x6C => {
                    if type4 > 7 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector average encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                0x6D => {
                    if !(4..=9).contains(&type4) || flags & !0xF != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vgather encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                0x6E => {
                    if (flags & 0x3) > 2 || flags & !0x7 != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vdot4 encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                    check_vr_register(type4 as usize, pc)?;
                }
                0x6F => {
                    if type4 > 7 || rb != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vector population-count encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                0x80 => {
                    if type4 > 5 || flags > 1 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vextmul encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                0x82 => {
                    if type4 != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vq15mulr encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                0x84 => {
                    if type4 != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid vdot2 encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                    check_vr_register(rb, pc)?;
                }
                0x86 => {
                    if type4 > 3 || rb != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid pairwise extended-add encoding"
                        )));
                    }
                    check_vr_register(rd, pc)?;
                    check_vr_register(ra, pc)?;
                }
                0x7B | 0x7C => {
                    if type4 != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid {} encoding",
                            if opcode == 0x7B { "pext" } else { "pdep" }
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                0x7D => {
                    if type4 > 7 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid crc32c encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                0x4A | 0x4B => {
                    if !matches!(type4, 0 | I32_SELECTOR) || flags != 0 {
                        return Err(error(format!("instruction {pc}: invalid rotate encoding")));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                0x70 | 0x71 => {
                    if type4 > 7 || flags & !0x3 != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid indexed memory encoding"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                    check_memory_base_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                }
                0x72 => {
                    let offset = (word & 0x000F_FFFF) as usize;
                    if offset >= global_size {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: global address is out of bounds"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                }
                0x73 => {
                    let target = (word & 0x000F_FFFF) as usize;
                    if target >= functions.len() {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: function address is out of bounds"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                }
                0x74 => {
                    let offset = (word & 0x000F_FFFF) as usize;
                    if offset >= tls_size {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: TLS address is out of bounds"
                        )));
                    }
                    check_gpr_destination(rd, pc)?;
                }
                0x75 => {
                    let rc = type4 as usize;
                    if flags & 0xF0 != 0 || flags & 0x3 > 2 || rd == rc {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid alu.ovf encoding"
                        )));
                    }
                    check_gpr_register(rd, pc)?;
                    check_gpr_register(ra, pc)?;
                    check_gpr_register(rb, pc)?;
                    check_gpr_register(rc, pc)?;
                }
                0x77 => {
                    let tag_index = (word & 0x000F_FFFF) as usize;
                    if rd != 0 || tag_index >= tags_count {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid eh.throw encoding or tag index"
                        )));
                    }
                }
                0x78 | 0x79 => {
                    if rd != 0 || rb != 0 || type4 != 0 || flags != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid eh.throw.ref/eh.drop encoding"
                        )));
                    }
                    check_gpr_register(ra, pc)?;
                }
                0x7A => {
                    if word & 0x00FF_FFFF != 0 {
                        return Err(error(format!(
                            "function {function_index}, instruction {pc}: invalid pause encoding"
                        )));
                    }
                }
                _ => {
                    return Err(error(format!(
                        "function {function_index}, instruction {pc}: opcode 0x{opcode:02X} is not supported by this interpreter"
                    )));
                }
            }
        }

        let last_opcode = (body[body.len() - 1] >> 24) as u8;
        if !matches!(last_opcode, 0x01 | 0x02 | 0x0A | 0x0E | 0x0F | 0x77 | 0x78) {
            return Err(error(format!(
                "function {function_index} does not end with a supported unconditional terminator"
            )));
        }
    }
    Ok(())
}

fn parse_functions(
    bytes: &[u8],
    code_word_count: usize,
    signatures: &[Signature],
) -> Result<Vec<Function>, KbcError> {
    let mut functions = Vec::with_capacity(bytes.len() / FUNCTION_RECORD_SIZE);
    let mut code_ranges = Vec::with_capacity(bytes.len() / FUNCTION_RECORD_SIZE);
    for (index, record) in bytes.chunks_exact(FUNCTION_RECORD_SIZE).enumerate() {
        let code_word_offset = read_u32(record, 0)? as usize;
        let instruction_count = read_u32(record, 4)? as usize;
        let signature_index = read_u32(record, 8)? as usize;
        let frame_bytes = read_u32(record, 12)?;
        if instruction_count == 0 {
            return Err(error(format!("function {index} has no instructions")));
        }
        if (code_word_offset as u64 + instruction_count as u64) > code_word_count as u64 {
            return Err(error(format!(
                "function {index} code range is out of bounds"
            )));
        }
        if signature_index >= signatures.len() {
            return Err(error(format!(
                "function {index} has an invalid signature index"
            )));
        }
        if frame_bytes % 32 != 0 {
            return Err(error(format!(
                "function {index} frame size is not 32-byte aligned"
            )));
        }
        let callee_saved_mask = read_u32(record, 16)?;
        if callee_saved_mask & !0x3C00_3C00 != 0 {
            return Err(error(format!(
                "function {index} has invalid callee-saved mask"
            )));
        }
        let flags = read_u32(record, 20)?;
        if flags & !1 != 0 {
            return Err(error(format!("function {index} has unsupported flags")));
        }
        code_ranges.push((
            code_word_offset,
            code_word_offset + instruction_count,
            index,
        ));
        functions.push(Function {
            code_word_offset,
            instruction_count,
            signature_index,
            frame_bytes,
            callee_saved_mask,
            flags,
        });
    }
    code_ranges.sort_unstable_by_key(|range| range.0);
    for pair in code_ranges.windows(2) {
        if pair[0].1 > pair[1].0 {
            return Err(error(format!(
                "functions {} and {} have overlapping code ranges",
                pair[0].2, pair[1].2
            )));
        }
    }
    Ok(functions)
}

fn validate_signatures(bytes: &[u8]) -> Result<Vec<Signature>, KbcError> {
    let mut cursor = 0usize;
    let mut signatures = Vec::new();
    while cursor < bytes.len() {
        if bytes.len() - cursor < 4 {
            return Err(error(".sigs ends inside a signature header"));
        }
        let cc = bytes[cursor];
        let flags = bytes[cursor + 1];
        let args = bytes[cursor + 2] as usize;
        let returns = bytes[cursor + 3] as usize;
        if !matches!(cc, 0 | 1) || flags != 0 {
            return Err(error("invalid calling convention or signature flags"));
        }
        let value_count = args
            .checked_add(returns)
            .ok_or_else(|| error("signature type count overflows"))?;
        let record_len = 4usize
            .checked_add(value_count)
            .ok_or_else(|| error("signature record size overflows"))?;
        let padded_len = record_len
            .checked_add(3)
            .map(|length| length & !3)
            .ok_or_else(|| error("signature alignment overflows"))?;
        if padded_len > bytes.len() - cursor {
            return Err(error(".sigs ends inside a signature"));
        }
        for ty in &bytes[cursor + 4..cursor + record_len] {
            if *ty == 0x13 {
                if cc == 1 {
                    return Err(error("extern c signature cannot use exnref (0x13)"));
                }
            } else if *ty == 0x14 {
                if cc == 1 {
                    return Err(error("extern c signature cannot use f32.gpr (0x14)"));
                }
            } else if *ty == 0x15 {
                if cc == 1 {
                    return Err(error("extern c signature cannot use v128 (0x15)"));
                }
            } else if !matches!(*ty, 0..=9 | 0x10..=0x12) {
                return Err(error(format!("unsupported signature type 0x{ty:02X}")));
            }
        }
        let value_types = &bytes[cursor + 4..cursor + record_len];
        signatures.push(Signature {
            calling_convention: cc,
            argument_types: value_types[..args].to_vec(),
            return_types: value_types[args..].to_vec(),
        });
        if bytes[cursor + record_len..cursor + padded_len]
            .iter()
            .any(|byte| *byte != 0)
        {
            return Err(error("signature padding must be zero"));
        }
        cursor += padded_len;
    }
    if signatures.is_empty() {
        return Err(error(".sigs must contain at least one signature"));
    }
    Ok(signatures)
}

fn parse_tags(
    bytes: &[u8],
    strings: &[u8],
    signatures: &[Signature],
) -> Result<Vec<ExceptionTag>, KbcError> {
    if !bytes.len().is_multiple_of(TAG_RECORD_SIZE) {
        return Err(error(".tags must contain complete 12-byte records"));
    }
    bytes
        .chunks_exact(TAG_RECORD_SIZE)
        .enumerate()
        .map(|(index, record)| {
            let signature_index = read_u32(record, 0)? as usize;
            let attr = read_u32(record, 4)?;
            let name_offset = read_u32(record, 8)?;
            if attr & !1 != 0 {
                return Err(error(format!("tag {index} has unsupported attributes")));
            }
            let signature = signatures
                .get(signature_index)
                .ok_or_else(|| error(format!("tag {index} has an invalid signature index")))?;
            if signature.calling_convention != 0
                || !signature.return_types.is_empty()
                || signature.argument_types.contains(&0x13)
            {
                return Err(error(format!(
                    "tag {index} has an invalid payload signature"
                )));
            }
            validate_register_only_signature(signature, 0, 0)
                .map_err(|_| error(format!("tag {index} payload does not fit in registers")))?;
            let imported = attr & 1 != 0;
            let name = if imported {
                if name_offset == u32::MAX {
                    return Err(error(format!(
                        "imported tag {index} must have a valid string name"
                    )));
                }
                Some(read_string(strings, name_offset as usize, "tag")?)
            } else if name_offset == u32::MAX {
                None
            } else {
                Some(read_string(strings, name_offset as usize, "tag")?)
            };
            Ok(ExceptionTag {
                signature_index,
                imported,
                name,
            })
        })
        .collect()
}

fn parse_eh(
    bytes: &[u8],
    functions: &[Function],
    tags: &[ExceptionTag],
) -> Result<(Vec<EhRegion>, Vec<EhClause>), KbcError> {
    if bytes.len() < 8 {
        return Err(error(".eh section is shorter than its 8-byte header"));
    }
    let region_count = read_u32(bytes, 0)? as usize;
    let clause_count = read_u32(bytes, 4)? as usize;
    let expected_len = region_count
        .checked_mul(EH_REGION_RECORD_SIZE)
        .and_then(|r| {
            clause_count
                .checked_mul(EH_CLAUSE_RECORD_SIZE)
                .and_then(|c| r.checked_add(c))
        })
        .and_then(|body| body.checked_add(8))
        .ok_or_else(|| error(".eh section size overflows"))?;
    if bytes.len() != expected_len {
        return Err(error(
            ".eh section byte length does not match header counts",
        ));
    }

    let regions_start = 8usize;
    let clauses_start = regions_start + region_count * EH_REGION_RECORD_SIZE;
    let mut regions = Vec::with_capacity(region_count);
    for index in 0..region_count {
        let offset = regions_start + index * EH_REGION_RECORD_SIZE;
        let function_index = read_u32(bytes, offset)? as usize;
        let start_word = read_u32(bytes, offset + 4)? as usize;
        let end_word = read_u32(bytes, offset + 8)? as usize;
        let raw_parent = read_u32(bytes, offset + 12)?;
        let clause_start = read_u32(bytes, offset + 16)? as usize;
        let region_clause_count = read_u32(bytes, offset + 20)? as usize;
        let function = functions
            .get(function_index)
            .ok_or_else(|| error(format!("EH region {index} references invalid function")))?;
        if start_word >= end_word || end_word > function.instruction_count {
            return Err(error(format!(
                "EH region {index} has out-of-bounds or empty instruction range"
            )));
        }
        if clause_start
            .checked_add(region_clause_count)
            .is_none_or(|end| end > clause_count)
        {
            return Err(error(format!(
                "EH region {index} clause range is out of bounds"
            )));
        }
        if let Some(prev) = regions.last() {
            let prev: &EhRegion = prev;
            if (prev.function_index, prev.start_word) > (function_index, start_word) {
                return Err(error(format!(
                    "EH regions must be sorted by (func_idx, start_word) at region {index}"
                )));
            }
        }
        let parent_index = if raw_parent == u32::MAX {
            None
        } else {
            let p = raw_parent as usize;
            if p >= region_count || p == index {
                return Err(error(format!(
                    "EH region {index} has an invalid parent index"
                )));
            }
            Some(p)
        };
        regions.push(EhRegion {
            function_index,
            start_word,
            end_word,
            parent_index,
            depth: 0,
            clause_start,
            clause_count: region_clause_count,
        });
    }

    for index in 0..region_count {
        if let Some(parent_index) = regions[index].parent_index {
            let parent = &regions[parent_index];
            let child = &regions[index];
            if parent.function_index != child.function_index
                || parent.start_word > child.start_word
                || child.end_word > parent.end_word
            {
                return Err(error(format!(
                    "EH region {index} is not strictly contained in its parent region"
                )));
            }
        }
        let mut depth = 0usize;
        let mut cursor = regions[index].parent_index;
        while let Some(parent_index) = cursor {
            depth += 1;
            if depth >= region_count {
                return Err(error(format!(
                    "EH region {index} contains a cycle in parent links"
                )));
            }
            cursor = regions[parent_index].parent_index;
        }
        regions[index].depth = depth;
    }

    let mut last_end_by_parent: HashMap<(usize, Option<usize>), usize> = HashMap::new();
    for (index, region) in regions.iter().enumerate() {
        let key = (region.function_index, region.parent_index);
        if let Some(&prev_end) = last_end_by_parent.get(&key)
            && region.start_word < prev_end
        {
            return Err(error(format!(
                "EH region {index} overlaps a sibling region"
            )));
        }
        last_end_by_parent.insert(key, region.end_word);
    }

    let mut clauses = Vec::with_capacity(clause_count);
    for index in 0..clause_count {
        let offset = clauses_start + index * EH_CLAUSE_RECORD_SIZE;
        let kind = read_u32(bytes, offset)?;
        let tag_index = read_u32(bytes, offset + 4)?;
        let target_word = read_u32(bytes, offset + 8)? as usize;
        match kind {
            0 | 1 => {
                if (tag_index as usize) >= tags.len() {
                    return Err(error(format!(
                        "EH clause {index} references an out-of-bounds tag"
                    )));
                }
            }
            2 | 3 => {
                if tag_index != u32::MAX {
                    return Err(error(format!(
                        "EH catch-all clause {index} must use tag_idx 0xFFFFFFFF"
                    )));
                }
            }
            _ => {
                return Err(error(format!(
                    "EH clause {index} has unknown kind 0x{kind:X}"
                )));
            }
        }
        clauses.push(EhClause {
            kind,
            tag_index,
            target_word,
        });
    }

    for (region_index, region) in regions.iter().enumerate() {
        let function = &functions[region.function_index];
        let mut seen_catch_all = false;
        for clause in &clauses[region.clause_start..region.clause_start + region.clause_count] {
            if seen_catch_all {
                return Err(error(format!(
                    "EH region {region_index} has a clause after catch.all/catch.all.ref"
                )));
            }
            if matches!(clause.kind, 2 | 3) {
                seen_catch_all = true;
            }
            if clause.target_word >= function.instruction_count
                || (clause.target_word >= region.start_word && clause.target_word < region.end_word)
            {
                return Err(error(format!(
                    "EH region {region_index} handler target must lie in function and outside protected range"
                )));
            }
        }
    }

    Ok((regions, clauses))
}

fn parse_imports(
    bytes: &[u8],
    strings: &[u8],
    signatures: &[Signature],
) -> Result<Vec<Import>, KbcError> {
    if !bytes.len().is_multiple_of(8) {
        return Err(error(".imports must contain complete 8-byte records"));
    }
    bytes
        .chunks_exact(8)
        .enumerate()
        .map(|(index, record)| {
            let name_offset = read_u32(record, 0)? as usize;
            let signature_index = read_u32(record, 4)? as usize;
            let signature = signatures
                .get(signature_index)
                .ok_or_else(|| error(format!("import {index} has an invalid signature index")))?;
            validate_ffi_signature(signature).map_err(|_| {
                error(format!(
                    "import {index} has an unsupported extern c signature"
                ))
            })?;
            Ok(Import {
                name: read_string(strings, name_offset, "import")?,
                signature_index,
            })
        })
        .collect()
}

fn parse_exports(
    bytes: &[u8],
    strings: &[u8],
    functions: &[Function],
    signatures: &[Signature],
) -> Result<Vec<Export>, KbcError> {
    if !bytes.len().is_multiple_of(8) {
        return Err(error(".exports must contain complete 8-byte records"));
    }
    bytes
        .chunks_exact(8)
        .enumerate()
        .map(|(index, record)| {
            let name_offset = read_u32(record, 0)? as usize;
            let function_index = read_u32(record, 4)? as usize;
            let function = functions
                .get(function_index)
                .ok_or_else(|| error(format!("export {index} has an invalid function index")))?;
            if function.flags & 1 == 0
                || signatures[function.signature_index].calling_convention != 1
            {
                return Err(error(format!(
                    "export {index} does not name an extern c callback function"
                )));
            }
            validate_ffi_signature(&signatures[function.signature_index]).map_err(|_| {
                error(format!(
                    "export {index} has an unsupported extern c signature"
                ))
            })?;
            Ok(Export {
                name: read_string(strings, name_offset, "export")?,
                function_index,
            })
        })
        .collect()
}

fn read_string(strings: &[u8], offset: usize, owner: &str) -> Result<String, KbcError> {
    let remaining = strings
        .get(offset..)
        .ok_or_else(|| error(format!("{owner} name offset is out of bounds")))?;
    let end = remaining
        .iter()
        .position(|byte| *byte == 0)
        .ok_or_else(|| error(format!("{owner} name is not null-terminated")))?;
    if end == 0 {
        return Err(error(format!("{owner} name cannot be empty")));
    }
    std::str::from_utf8(&remaining[..end])
        .map(str::to_owned)
        .map_err(|_| error(format!("{owner} name is not valid UTF-8")))
}

fn validate_ffi_signature(signature: &Signature) -> Result<(), KbcError> {
    if signature.calling_convention != 1
        || signature.return_types.len() > 1
        || signature
            .argument_types
            .iter()
            .any(|ty| !matches!(*ty, 0..=9 | 0x10))
        || signature
            .return_types
            .iter()
            .any(|ty| !matches!(*ty, 0..=9 | 0x10))
    {
        return Err(error("unsupported extern c signature"));
    }
    Ok(())
}

fn validate_callable_signature(
    signature: &Signature,
    require_register_only_args: bool,
    function_index: usize,
    pc: usize,
) -> Result<(), KbcError> {
    if signature.calling_convention != 0 {
        return Err(error(format!(
            "function {function_index}, instruction {pc}: call uses an unsupported signature"
        )));
    }
    if require_register_only_args {
        validate_register_only_signature(signature, function_index, pc)
    } else {
        validate_internal_signature(signature, function_index, pc)
    }
}

fn validate_internal_signature(
    signature: &Signature,
    function_index: usize,
    pc: usize,
) -> Result<(), KbcError> {
    let supported_type =
        |type_code: &u8| matches!(*type_code, 0..=9 | 0x10 | 0x11 | 0x13 | 0x14 | 0x15);
    let gpr_returns = signature
        .return_types
        .iter()
        .filter(|ty| matches!(**ty, 0..=7 | 0x10 | 0x13 | 0x14))
        .count();
    let vector_returns = signature
        .return_types
        .iter()
        .filter(|ty| matches!(**ty, 8 | 9 | 0x11 | 0x15))
        .count();
    if gpr_returns > 2
        || vector_returns > 2
        || signature
            .argument_types
            .iter()
            .any(|ty| !supported_type(ty))
        || signature.return_types.iter().any(|ty| !supported_type(ty))
    {
        return Err(error(format!(
            "function {function_index}, instruction {pc}: call uses an unsupported signature"
        )));
    }
    Ok(())
}

fn validate_register_only_signature(
    signature: &Signature,
    function_index: usize,
    pc: usize,
) -> Result<(), KbcError> {
    validate_internal_signature(signature, function_index, pc)?;
    let gpr_args = signature
        .argument_types
        .iter()
        .filter(|ty| matches!(**ty, 0..=7 | 0x10 | 0x13 | 0x14))
        .count();
    let vector_args = signature
        .argument_types
        .iter()
        .filter(|ty| matches!(**ty, 8 | 9 | 0x11 | 0x15))
        .count();
    if signature.argument_types.len() > 16 || gpr_args > 8 || vector_args > 8 {
        return Err(error(format!(
            "function {function_index}, instruction {pc}: call uses an unsupported signature"
        )));
    }
    Ok(())
}

fn check_gpr_destination(rd: usize, pc: usize) -> Result<(), KbcError> {
    check_gpr_register(rd, pc)
}

fn check_gpr_register(register: usize, pc: usize) -> Result<(), KbcError> {
    if register == 15 {
        return Err(error(format!(
            "instruction {pc} accesses the reserved stack-pointer register"
        )));
    }
    Ok(())
}

fn check_memory_base_register(register: usize, pc: usize) -> Result<(), KbcError> {
    if register == 15 {
        Ok(())
    } else {
        check_gpr_register(register, pc)
    }
}

fn check_vr_register(register: usize, pc: usize) -> Result<(), KbcError> {
    if register >= 14 {
        return Err(error(format!(
            "instruction {pc} accesses reserved vector register vr{register}"
        )));
    }
    Ok(())
}

fn check_target(
    function: &Function,
    pc: usize,
    offset: i64,
    function_index: usize,
) -> Result<(), KbcError> {
    let target = pc as i64 + 1 + offset;
    if target < 0 || target >= function.instruction_count as i64 {
        return Err(error(format!(
            "function {function_index}, instruction {pc}: branch target is out of bounds"
        )));
    }
    Ok(())
}

fn branch_target(pc: usize, offset: i64) -> Result<usize, KbcError> {
    let target = pc as i64 + 1 + offset;
    usize::try_from(target).map_err(|_| error("negative branch target"))
}

fn compare_int(a: u64, b: u64, condition: u8) -> Result<bool, KbcError> {
    Ok(match condition {
        0 => a == b,
        1 => a != b,
        2 => (a as i64) < (b as i64),
        3 => (a as i64) >= (b as i64),
        4 => (a as i64) <= (b as i64),
        5 => (a as i64) > (b as i64),
        6 => a < b,
        7 => a >= b,
        8 => a <= b,
        9 => a > b,
        _ => return Err(error("invalid integer comparison condition")),
    })
}

fn compare_int_i32(a: u64, b: u64, condition: u8) -> Result<bool, KbcError> {
    let (a, b) = if condition <= 5 {
        (
            (a as u32 as i32 as i64) as u64,
            (b as u32 as i32 as i64) as u64,
        )
    } else {
        (u64::from(a as u32), u64::from(b as u32))
    };
    compare_int(a, b, condition)
}

fn section_alignment(kind: usize) -> usize {
    match kind {
        1 | 2 | 12 => 32,
        8 => 8,
        10 => 1,
        _ => 4,
    }
}

fn section_slice<'a>(
    bytes: &'a [u8],
    sections: &[Option<(usize, usize)>; 16],
    kind: usize,
    name: &str,
) -> Result<&'a [u8], KbcError> {
    let (offset, size) =
        sections[kind].ok_or_else(|| error(format!("required .{name} section is missing")))?;
    bytes
        .get(offset..offset + size)
        .ok_or_else(|| error(format!(".{name} section is out of bounds")))
}

fn atomic_order(order: u8) -> Result<std::sync::atomic::Ordering, KbcError> {
    use std::sync::atomic::Ordering;
    match order {
        0 => Ok(Ordering::Relaxed),
        1 => Ok(Ordering::Acquire),
        2 => Ok(Ordering::Release),
        3 => Ok(Ordering::AcqRel),
        4 => Ok(Ordering::SeqCst),
        _ => Err(error("invalid atomic memory ordering")),
    }
}

fn execute_atomic(
    module: &mut Module,
    regs: &mut [u64; 16],
    opcode: u8,
    word: u32,
) -> Result<(), KbcError> {
    use std::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering, fence};
    let rd = ((word >> 20) & 0xF) as usize;
    let ra = ((word >> 16) & 0xF) as usize;
    let rb = ((word >> 12) & 0xF) as usize;
    let rc = ((word >> 8) & 0xF) as usize;
    let flags = word as u8;

    if opcode == 0x37 {
        let order = atomic_order(flags)?;
        if order == Ordering::Relaxed {
            return Err(error("atomic fence cannot use relaxed ordering"));
        }
        fence(order);
        return Ok(());
    }

    let width = 1usize << ((flags >> 3) & 0x3);
    let order = atomic_order(flags & 0x7)?;
    let address = regs[ra];
    if !address.is_multiple_of(width as u64) {
        return Err(error("atomic memory address is misaligned"));
    }
    if opcode == 0x33
        && memory_range(
            module.rodata.as_ptr() as usize as u64,
            module.rodata.len(),
            address,
            width,
        )
        .is_some()
    {
        let value = module.load_scalar(address, width, false)?;
        if matches!(order, Ordering::Acquire | Ordering::SeqCst) {
            fence(order);
        }
        regs[rd] = value;
        return Ok(());
    }
    let pointer = module.atomic_pointer(address, width)?;
    let failure_order = match order {
        Ordering::Acquire | Ordering::AcqRel => Ordering::Acquire,
        Ordering::Release => Ordering::Relaxed,
        other => other,
    };
    macro_rules! execute_width {
        ($atomic:ty, $value:ty) => {{
            // The pointer is aligned and in bounds in a stable, 32-byte-aligned guest allocation.
            let atomic = unsafe { <$atomic>::from_ptr(pointer.cast::<$value>()) };
            match opcode {
                0x33 => regs[rd] = atomic.load(order) as u64,
                0x34 => atomic.store(regs[rb] as $value, order),
                0x35 => {
                    let observed = atomic
                        .compare_exchange(
                            regs[rb] as $value,
                            regs[rc] as $value,
                            order,
                            failure_order,
                        )
                        .unwrap_or_else(|value| value);
                    regs[rd] = observed as u64;
                }
                0x36 => {
                    let operand = regs[rb] as $value;
                    let old = match flags >> 5 {
                        0 => atomic.swap(operand, order),
                        1 => atomic.fetch_add(operand, order),
                        2 => atomic.fetch_sub(operand, order),
                        3 => atomic.fetch_and(operand, order),
                        4 => atomic.fetch_or(operand, order),
                        5 => atomic.fetch_xor(operand, order),
                        _ => return Err(error("invalid atomic read-modify-write operation")),
                    };
                    regs[rd] = old as u64;
                }
                _ => return Err(error("invalid atomic opcode")),
            }
        }};
    }
    match width {
        1 => execute_width!(AtomicU8, u8),
        2 => execute_width!(AtomicU16, u16),
        4 => execute_width!(AtomicU32, u32),
        8 => execute_width!(AtomicU64, u64),
        _ => unreachable!("encoded atomic access widths are one of 1, 2, 4, or 8"),
    }
    Ok(())
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, KbcError> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| error("unexpected end of file"))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, KbcError> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| error("unexpected end of file"))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn sign_extend(value: u32, bits: u32) -> i64 {
    ((value << (32 - bits)) as i32 >> (32 - bits)) as i64
}

fn crc32c(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0x82F6_3B78 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

fn crc32c_update(mut crc: u32, mut data: u64, width: usize) -> u32 {
    for _ in 0..width {
        crc ^= (data & 0xFF) as u32;
        data >>= 8;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0x82F6_3B78 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    crc
}

fn pext64(value: u64, mut mask: u64) -> u64 {
    let mut result = 0;
    let mut output_bit = 1;
    while mask != 0 {
        let bit = mask & mask.wrapping_neg();
        if value & bit != 0 {
            result |= output_bit;
        }
        mask &= mask - 1;
        output_bit <<= 1;
    }
    result
}

fn pdep64(mut value: u64, mut mask: u64) -> u64 {
    let mut result = 0;
    while mask != 0 {
        let bit = mask & mask.wrapping_neg();
        result |= (value & 1) * bit;
        value >>= 1;
        mask &= mask - 1;
    }
    result
}

fn error(message: impl Into<String>) -> KbcError {
    KbcError(message.into())
}

#[cfg(test)]
mod tests;
