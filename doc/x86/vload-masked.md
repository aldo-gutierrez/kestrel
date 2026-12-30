# `vload.masked`: byte/word path retained

The AOT path currently uses scalar lane loops. For i8/i16 masked loads, AVX2
has no fault-suppressing byte/word load instruction. AVX2 does have
fault-suppressing mask-load forms for 32/64-bit lanes. An unmasked vector load
followed by a blend would read inactive lanes, violating the KBC requirement
that inactive lanes are never read and never fault. AVX-512BW offers optional
masked byte/word loads, but this backend has no AVX-512 runtime dispatch.

No AVX2 byte/word load optimization was retained.

V128 aliases visit only the low-half lane count and clear bytes 16–31 of the
destination. The checked scalar loop reads only active lanes for every
element width, preserving fault suppression at the selected width.
