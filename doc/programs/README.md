# Kestrel Example Programs

These workloads are intended to become end-to-end examples and benchmarks for
Kestrel. Each will have C and Rust reference implementations, followed by a
KBC implementation and a C/SIMDe AOT result.

## Comparison rules

- Keep the workload dimensions, generated input, algorithm, and observable
  result identical across implementations.
- Generate inputs deterministically from the formulas in each program spec;
  do not use clocks, random seeds, or host-dependent data.
- Check correctness before timing. Do not print or allocate inside the timed
  region unless the program spec explicitly requires it.
- Compare integer results exactly. Compare floating-point results using the
  tolerance stated by that program.
- A 64-bit FNV-1a checksum uses offset basis `14695981039346656037` and prime
  `1099511628211`, with multiplication wrapping modulo 2^64. For integer
  arrays, hash each element's little-endian byte representation.
- Record compiler versions, optimization flags, target CPU/features, and
  benchmark repetitions with each performance result.

The first four programs are deterministic compute/data workloads. The fifth
focuses on host integration and always-enabled runtime behavior, so its
thread count and host callbacks are part of its input contract.

## Programs

| Program | Main purpose | KBC features emphasized |
|---|---|---|
| [PPM image pipeline](ppm-image-pipeline.md) | A visible SIMD image workload | Vector memory, masks, shuffles, gather, reductions |
| [Quantized MLP](quantized-mlp.md) | Small int8 inference workload | `vdot4`, vector conversions, `f16` scale |
| [RLE codec](rle-codec.md) | Byte-oriented scalar workload | Integer ALU, indexed memory, control flow |
| [Particle simulation](particle-simulation.md) | Floating-point numerical workload | Scalar/vector FP, FMA, reductions |
| [Host integration](host-integration.md) | Runtime and ABI demonstration | Imports/exports, atomics, TLS, exceptions |

The separate [threaded invoices example](../../examples/programs/README.md#threaded-invoices)
uses C and Rust host libraries with the same KBC workload to exercise the AOT
native boundary and a shared heap.
The [interactive ray scene](../../examples/programs/README.md#interactive-ray-scene)
compares a V128 KBC ray tracer against C and Rust reference renderers.

These examples complement rather than replace the opcode conformance corpus.
The conformance suite remains responsible for exercising every allocated
opcode and encoding variant, including instructions that do not naturally
belong in a useful application.
