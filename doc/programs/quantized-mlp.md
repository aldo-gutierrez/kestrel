# Quantized Tiny MLP

## Purpose

Exercise KBC's quantized dot-product and reduced-precision conversion features
in a small inference workload that can be implemented without model downloads
or third-party dependencies.

## Workload

- Input: 70 signed 8-bit features, representing a 7-by-10 sensor sample.
- Hidden layer: 16 units.
- Output layer: 10 class scores.
- Generate input element `i` as `((37*i + 11) mod 255) - 127`, for `i` from
  0 through 69.
- Generate first-layer weight `(i, j)` as
  `((17*i + 29*j + 3) mod 255) - 127`.
- Generate second-layer weight `(i, j)` as
  `((13*i + 31*j + 7) mod 255) - 127`.
- Generate each bias as `((19*j + 5) mod 31) - 15`, in accumulator units.

Indices in these formulas are zero-based. The modulo operation is unsigned;
subtract 127 or 15 only after taking the remainder.

## Algorithm

For each hidden unit, compute the signed 8-bit dot product plus its bias in a
32-bit accumulator. Pad the 70-element input and corresponding weight vectors
with zeroes to the next 32-byte boundary when packing vector operands. Quantize
the result with an arithmetic right shift by 7, then clamp to `[0, 127]` (ReLU
in the hidden layer). Use these quantized hidden values as the inputs to the
second signed 8-bit dot-product layer. Add the second-layer bias without
intermediate saturation.

Convert each output accumulator to `f32`, multiply by the exact scale `0.125`
(also represented as IEEE-754 binary16 `0x3000`), then round each score to
IEEE-754 binary16 using round-to-nearest, ties-to-even. The predicted class is
the index of the greatest score before binary16 rounding; ties go to the
lowest index.

All accumulator additions and multiply-accumulates wrap as specified for the
selected KBC operation. The defined workload values are expected to stay
within signed 32-bit range.

## Observable result

Return or print:

- all 10 integer output accumulators;
- all 10 scaled binary16 score bit patterns;
- the predicted class; and
- a 64-bit FNV-1a checksum of the accumulators, hashing each signed 32-bit
  value's little-endian byte representation.

Integer accumulators and predicted class must match exactly. Scaled scores
must match their binary16 bit patterns exactly.

## KBC features to exercise

Use `vdot4` with signed-byte inputs and weights, including groups that do not
fill the final vector; vector loads and stores; vector max/reduction for class
selection; and `vcvt.widen` / `vcvt.narrow` with `CAP_AI_TYPES` to widen the
scale and round the final scores to binary16. Require `CAP_AI_ML` and
`CAP_AI_TYPES`. Keep a scalar reference path for checking the dot-product
results.

## Current implementation status

The initial KBC workload is a scalar fallback: it generates the defined inputs
and weights, computes both dot-product layers, quantizes the hidden layer,
converts the scaled scores to binary16 with round-to-nearest/ties-to-even, and
returns a fingerprint over the accumulators, score bits, and predicted class.
The C and Rust references print all requested values and match that fingerprint.
The AOT C output also matches the interpreter, but this implementation does
not yet use `vdot4`, vector loads/stores, or `vcvt.widen`/`vcvt.narrow`.
Implementing those AVX2 lowerings and using them in the KBC program remains
future work.
