# `vstore.masked`: byte/word path retained

The AOT path currently uses scalar lane loops. For i8/i16, the scalar loop
checks and writes only active lanes. A prototype used
`_mm_maskmoveu_si128` on each 128-bit half after a full-range safety check and
an `mfence`. It was much slower: i8 changed from 66.254 ms to 424.174 ms and
i16 from 38.538 ms to 419.160 ms; the vector version won 0/15 paired runs for
both cases. The prototype was removed.

Keep the fault-safe scalar implementation until a faster store can preserve
inactive-lane non-writes and the required memory ordering. The 32/64-bit
masked-store paths were not benchmarked in this pass.

V128 aliases visit only the low-half lane count. Inactive lanes are still
skipped before address validation, so no inactive V128 lane can fault or
write memory.
