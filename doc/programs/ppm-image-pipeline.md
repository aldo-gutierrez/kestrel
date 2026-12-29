# PPM Image Pipeline

## Purpose

Provide a small, visible workload for KBC's 256-bit vector operations. It
should be the first end-to-end assembly example because its input and output
are easy to inspect and its row lengths exercise masked tails.

## Workload

- Image size: 19 pixels wide by 13 pixels high, RGB8.
- Generate each input pixel at `(x, y)` as:
  - `R = (17*x + 13*y + 29) mod 256`
  - `G = (7*x + 23*y + 71) mod 256`
  - `B = (31*x + 5*y + 11) mod 256`
- Use no external image files in the baseline workload.

## Algorithm

1. Convert each pixel to grayscale using integer Rec. 601 coefficients:
   `Y = (77*R + 150*G + 29*B + 128) >> 8`.
2. Apply a 3-by-3 box blur to the grayscale image. Clamp sample coordinates
   outside the image to the nearest edge pixel, and round with
   `(sum_of_9_samples + 4) / 9`.
3. Apply a fixed 256-entry gamma lookup table defined by
   `gamma[i] = (i*i + 127) / 255`.
4. Mark an output pixel as lit when its gamma-adjusted value is at least 128.
5. Count lit pixels and build a 16-bin histogram using
   `bin = gamma_value >> 4`.

All divisions above are unsigned integer division. The input is exactly 247
pixels; do not pad the logical image or count padded vector lanes.

## Observable result

Return or print:

- the 247 gamma-adjusted output bytes, in row-major order;
- optionally, a PGM P5 preview containing those bytes (exclude its header from
  the timed region and checksum);
- the 16 histogram counters;
- the lit-pixel count; and
- a 64-bit FNV-1a checksum of the output bytes.

The output bytes and integer summaries must match exactly across C, Rust, and
KBC implementations.

## KBC features to exercise

Use vector loads/stores, including a masked tail; vector integer arithmetic,
compare/select, shifts, byte shuffles and zip/unzip for RGB channel handling;
`vgather` for the gamma table; and a horizontal reduction for summary values.
Use aligned vector access where the buffer layout permits it and unaligned
access for ordinary pixel rows. Do not access inactive tail lanes.

## Current implementation status

The initial KBC workload is correctness-complete, but most pixel work is scalar:
RGB-to-grayscale conversion, the nine-sample blur, gamma lookups, and histogram
and lit-pixel counting all run one pixel at a time. Afterward, it copies the
224-byte output prefix with seven unaligned 32-byte AVX2 loads/stores; the
remaining 23-byte tail uses checked scalar accesses. This exercises AVX2 data
movement, not vectorized pixel computation. Matching C, Rust, interpreter, and
AOT result fingerprints validates equivalent output, but does not demonstrate
SIMD acceleration.

Follow-up AOT/KBC work is to vectorize pixel arithmetic and RGB channel
handling, add `vgather` lowering for gamma lookups, vectorize reductions and
histogram work, and implement masked-tail operations without accessing
inactive lanes. The current AOT backend does not yet lower those vector
arithmetic, gather, or masked-tail instructions.
