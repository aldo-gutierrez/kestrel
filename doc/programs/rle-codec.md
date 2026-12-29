# RLE Codec and Checksum

## Purpose

Provide a compact byte-oriented workload for scalar integer, memory, and
control-flow instructions. The packet format is deliberately small enough to
implement directly in KBC assembly.

## Input

Construct one input byte stream by concatenating:

1. For each block `b` from 0 through 15, 96 literal bytes
   `byte[i] = (31*b + 73*i + 19) mod 256`, for `i` from 0 through 95.
2. After each block, `3 + b` copies of byte `(17*b) mod 256`.
3. After all 16 blocks, 130 copies of byte `0xA5`.

The resulting input is fixed and contains both literals and runs.

## Packet format and algorithm

Encode packets greedily from left to right:

- A literal packet has a control byte in `0x00..0x7F`; its literal count is
  `control + 1`, followed by that many bytes.
- A repeated-byte packet has a control byte in `0x80..0xFF`; its run count is
  `(control & 0x7F) + 3`, followed by the repeated byte.
- Encode a run when the next three or more input bytes are equal. Extend it to
  at most 130 bytes. Otherwise, extend a literal packet to at most 128 bytes,
  stopping before the next run of at least three equal bytes.
- The decoder must reject truncated packets and output overruns.

Compute 64-bit FNV-1a checksums of the input, encoded stream, and decoded
stream. Use the standard offset basis `14695981039346656037` and prime
`1099511628211`, wrapping multiplication modulo 2^64.

## Observable result

Return or print the encoded byte stream, its length, all three checksums, and
whether decoding reproduced the original input exactly. The encoded bytes,
length, and checksums must match exactly across implementations.

The standalone C and Rust programs print the encoded stream as lowercase hex.
The KBC entry function returns a 64-bit result fingerprint in `r0`:

`input_fnv64 XOR rotl(encoded_fnv64, 17) XOR rotl(decoded_fnv64, 37) XOR encoded_length`

All operations in this expression are 64-bit, with rotations and XOR as
defined by KBC.

For this fixed workload, `input_len = 1834`, `encoded_len = 1586`,
`input_fnv64 = 0x524f94ab959c5abf`, `encoded_fnv64 = 0x2ced04adc9465791`,
`decoded_fnv64 = 0x524f94ab959c5abf`, and `result = 0xe89f51cd734c9025`.

## KBC features to exercise

Use scalar byte loads/stores, including `ld.idx` / `st.idx`, address arithmetic,
loops, conditional branches, integer comparisons, bitwise operations, shifts,
and rotates. Use a branch table to dispatch packet kinds and a direct call for
the checksum helper. The normal workload must not trigger a trap;
malformed-packet tests must verify the decoder's error path separately.
Instructions such as `clz`, `ctz`, `popcnt`, `bswap`, and checked arithmetic
remain covered by the opcode conformance corpus rather than being forced into
this codec.
