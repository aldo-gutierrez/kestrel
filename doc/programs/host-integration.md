# Host Integration and Runtime Features

## Purpose

Demonstrate KBC module integration features that are not naturally covered by
the data-processing workloads: host imports, exports, callbacks, atomics, TLS,
and structured exceptions.

## Workload

- Run 4 host workers, each assigned 256 jobs.
- A job is identified by `(worker_id, job_index)`, with indices starting at
  zero.
- Each worker calls the same exported KBC worker function on its own host
  thread.
- The host import `transform(worker_id, job_index)` returns
  `(worker_id << 32) | job_index`.
- Jobs whose index is divisible by 97 raise a tagged KBC exception carrying
  `worker_id` and `job_index` as payload. An inner
  region catches the tag by reference; for indices also divisible by 194, it
  rethrows to an outer catch-all-by-reference region. Both paths drop the
  exception reference, count the job as handled, and continue. Other
  exceptions are errors.

## Algorithm and observable result

Initialize the shared counter and maximum with atomic stores before starting
workers. For each job not raising the tagged exception, add one to the shared
64-bit counter with atomic read-modify-write and add the imported transform
value to a per-worker TLS accumulator. Maintain a shared maximum job identifier
with a compare-and-swap loop. Each worker executes a sequentially consistent
fence before returning; after joining workers, the host reads the final
counter and maximum atomically. Return each worker's TLS accumulator to the
host when that worker completes.

Return or print:

- total jobs processed;
- total tagged exceptions handled;
- final atomic counter (`1012`);
- maximum job identifier observed (`(3 << 32) | 255`);
- the four per-worker TLS sums; and
- the sum of the worker results.

These values must be deterministic regardless of worker scheduling. The C and
Rust references must use equivalent host-thread, atomic, thread-local, and
tagged-error behavior. With the defined ranges, 12 jobs raise the tagged
exception and 8 of those exercise the rethrow path. Host output order is not
part of the result.

## KBC features to exercise

Atomic, TLS, and exception-handling features are always enabled. Exercise
atomic load/store, read-modify-write, compare-and-swap, and fence operations;
`tls.addr`; `call.ffi`; exported callbacks; typed indirect calls and tail calls;
and tagged exceptions including catch-by-reference, drop, and rethrow. Include a
function-pointer table initialized through a relocation. Keep host imports
deterministic and free of I/O inside the measured workload.

## Comparison note

This is a runtime integration test as well as a program. Benchmark it
separately from the four compute workloads, since thread startup and host
callback costs can dominate execution time. Report both end-to-end time and,
where possible, time spent inside the KBC module.

## Current implementation status

The C and Rust references and a KBC module are implemented and cross-checked.
The KBC module exercises the transform host import, exported worker/summary
functions, atomic counter/max updates, per-thread TLS, and tagged exceptions
with catch-by-reference, drop, and rethrow. The C and Rust references print
the detailed counters and TLS sums; the KBC integration test checks the same
values through exported functions and a result fingerprint.

The test harness invokes the same mutable `Module` behind a mutex from four
host threads. This gives each thread a distinct KBC TLS block and exercises
the integration semantics, but serializes execution inside the interpreter.
Typed indirect/tail calls and a relocation-backed function-pointer table from
the feature wish list are not yet part of this workload. The AOT backend
supports TLS and local-tag exceptions, but its native import/export boundary
does not support this workload's existing import and export names, so this
remains an interpreter/runtime integration target rather than an AOT target.

The current deterministic reference result has TLS sums
`32349, 1086626758237, 2173253484125, 3259880210013` and fingerprint
`5bcc1cfc24d89136`. On Windows, the C reference uses `CreateThread`; when built
with MinGW, keep its `bin` directory on `PATH` at runtime so
`libwinpthread-1.dll` can be found.
