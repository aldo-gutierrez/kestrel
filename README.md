# kestrel
Kestrel VM

Kestrel is a portable, low-level CPU bytecode format called Kestrel Bytecode (KBC). It provides a deterministic, fixed-width binary target for compiling and running code across x86-64, ARM64, and RISC-V (RV64GC with RVV 1.0, minimum VLEN 128 bits) using interpreters, JITs, or AOT compilers.

Kestrel's interpreter and JIT can be very small and fast because every instruction is fixed-width, modules are statically verified in a linear pass, and backend lowering is straightforward across supported CPUs.
C and Rust code can be compiled into KBC. The project plans to support running .NET CLR, Java Virtual Machine bytecode, Python, PHP, WebAssembly, and other bytecode formats on top of KBC, with future bytecode-to-bytecode translation.

KBC can also be translated into C as a separate AOT route, potentially using portable SIMD through SIMDe (C) or Google Highway (C++), then compiled by an existing C/C++ toolchain.

See

[SPEC.md](doc/SPEC.md) for more details.

[MATRIX.md](doc/MATRIX.md) for a language and runtime matrix.
