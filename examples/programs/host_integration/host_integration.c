#include <inttypes.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#ifdef _WIN32
#include <windows.h>
#elif defined(__APPLE__)
#include <pthread.h>
#else
#include <threads.h>
#endif

enum {
    WORKER_COUNT = 4,
    JOBS_PER_WORKER = 256,
};

typedef struct {
    _Atomic uint64_t processed;
    _Atomic uint64_t counter;
    _Atomic uint64_t max_job;
    _Atomic uint64_t exceptions;
    _Atomic uint64_t rethrows;
} SharedState;

typedef struct {
    SharedState *shared;
    uint64_t worker_id;
    uint64_t tls_sum;
} WorkerArgs;

typedef struct {
    uint64_t tag;
    uint64_t worker_id;
    uint64_t job_index;
} TaggedError;

static _Thread_local uint64_t worker_tls_sum;

static uint64_t transform(uint64_t worker_id, uint64_t job_index) {
    return (worker_id << 32) | job_index;
}

static bool make_tagged_error(uint64_t worker_id, uint64_t job_index, TaggedError *error) {
    if (job_index % 97 != 0) {
        return false;
    }
    *error = (TaggedError){1, worker_id, job_index};
    return true;
}

static bool handle_tagged_error(SharedState *shared, const TaggedError *error) {
    if (error->tag != 1) {
        return false;
    }
    if (error->job_index % 194 == 0) {
        atomic_fetch_add_explicit(&shared->rethrows, 1, memory_order_seq_cst);
        atomic_fetch_add_explicit(&shared->exceptions, 1, memory_order_seq_cst);
        return true;
    }
    atomic_fetch_add_explicit(&shared->exceptions, 1, memory_order_seq_cst);
    return true;
}

#ifdef _WIN32
static DWORD WINAPI run_worker(LPVOID opaque) {
#elif defined(__APPLE__)
static void *run_worker(void *opaque) {
#else
static int run_worker(void *opaque) {
#endif
    WorkerArgs *args = opaque;
    SharedState *shared = args->shared;
    worker_tls_sum = 0;

    for (uint64_t job = 0; job < JOBS_PER_WORKER; ++job) {
        atomic_fetch_add_explicit(&shared->processed, 1, memory_order_seq_cst);
        TaggedError error;
        if (make_tagged_error(args->worker_id, job, &error)) {
            if (!handle_tagged_error(shared, &error)) {
#ifdef __APPLE__
                return (void *)(uintptr_t)1;
#else
                return -1;
#endif
            }
            continue;
        }

        const uint64_t value = transform(args->worker_id, job);
        atomic_fetch_add_explicit(&shared->counter, 1, memory_order_seq_cst);
        worker_tls_sum += value;

        const uint64_t candidate = value;
        uint64_t observed = atomic_load_explicit(&shared->max_job, memory_order_seq_cst);
        while (observed < candidate &&
               !atomic_compare_exchange_weak_explicit(
                   &shared->max_job,
                   &observed,
                   candidate,
                   memory_order_seq_cst,
                   memory_order_seq_cst)) {
        }
    }

    atomic_thread_fence(memory_order_seq_cst);
    args->tls_sum = worker_tls_sum;
#ifdef __APPLE__
    return NULL;
#else
    return 0;
#endif
}

static void hash_u64(uint64_t *hash, uint64_t value) {
    for (unsigned shift = 0; shift < 64; shift += 8) {
        *hash ^= (uint8_t)(value >> shift);
        *hash *= UINT64_C(1099511628211);
    }
}

int main(void) {
    SharedState shared;
    atomic_init(&shared.processed, 0);
    atomic_init(&shared.counter, 0);
    atomic_init(&shared.max_job, 0);
    atomic_init(&shared.exceptions, 0);
    atomic_init(&shared.rethrows, 0);

#ifdef _WIN32
    HANDLE threads[WORKER_COUNT];
#elif defined(__APPLE__)
    pthread_t threads[WORKER_COUNT];
#else
    thrd_t threads[WORKER_COUNT];
#endif
    WorkerArgs args[WORKER_COUNT];
    for (uint64_t worker = 0; worker < WORKER_COUNT; ++worker) {
        args[worker] = (WorkerArgs){&shared, worker, 0};
#ifdef _WIN32
        threads[worker] = CreateThread(NULL, 0, run_worker, &args[worker], 0, NULL);
        if (threads[worker] == NULL) {
#elif defined(__APPLE__)
        if (pthread_create(&threads[worker], NULL, run_worker, &args[worker]) != 0) {
#else
        if (thrd_create(&threads[worker], run_worker, &args[worker]) != thrd_success) {
#endif
            fputs("could not create worker thread\n", stderr);
            return 1;
        }
    }
#ifdef _WIN32
    if (WaitForMultipleObjects(WORKER_COUNT, threads, TRUE, INFINITE) == WAIT_FAILED) {
        fputs("could not join worker threads\n", stderr);
        return 1;
    }
    for (unsigned worker = 0; worker < WORKER_COUNT; ++worker) {
        DWORD exit_code;
        if (!GetExitCodeThread(threads[worker], &exit_code) || exit_code != 0) {
            fputs("worker thread failed\n", stderr);
            return 1;
        }
        CloseHandle(threads[worker]);
    }
#elif defined(__APPLE__)
    for (unsigned worker = 0; worker < WORKER_COUNT; ++worker) {
        void *result;
        if (pthread_join(threads[worker], &result) != 0 || result != NULL) {
            fputs("worker thread failed\n", stderr);
            return 1;
        }
    }
#else
    for (unsigned worker = 0; worker < WORKER_COUNT; ++worker) {
        int result;
        if (thrd_join(threads[worker], &result) != thrd_success || result != 0) {
            fputs("worker thread failed\n", stderr);
            return 1;
        }
    }
#endif

    uint64_t worker_sum = 0;
    for (unsigned worker = 0; worker < WORKER_COUNT; ++worker) {
        worker_sum += args[worker].tls_sum;
    }
    const uint64_t processed =
        atomic_load_explicit(&shared.processed, memory_order_seq_cst);
    const uint64_t exceptions =
        atomic_load_explicit(&shared.exceptions, memory_order_seq_cst);
    const uint64_t rethrows =
        atomic_load_explicit(&shared.rethrows, memory_order_seq_cst);
    const uint64_t counter = atomic_load_explicit(&shared.counter, memory_order_seq_cst);
    const uint64_t max_job = atomic_load_explicit(&shared.max_job, memory_order_seq_cst);

    uint64_t hash = UINT64_C(14695981039346656037);
    hash_u64(&hash, processed);
    hash_u64(&hash, exceptions);
    hash_u64(&hash, rethrows);
    hash_u64(&hash, counter);
    hash_u64(&hash, max_job);
    for (unsigned worker = 0; worker < WORKER_COUNT; ++worker) {
        hash_u64(&hash, args[worker].tls_sum);
    }
    hash_u64(&hash, worker_sum);

    printf("jobs_processed=%" PRIu64 "\n", processed);
    printf("exceptions_handled=%" PRIu64 "\n", exceptions);
    printf("rethrows=%" PRIu64 "\n", rethrows);
    printf("atomic_counter=%" PRIu64 "\n", counter);
    printf("max_job_id=%" PRIu64 "\n", max_job);
    fputs("tls_sums=", stdout);
    for (unsigned worker = 0; worker < WORKER_COUNT; ++worker) {
        printf("%s%" PRIu64, worker == 0 ? "" : ",", args[worker].tls_sum);
    }
    putchar('\n');
    printf("worker_sum=%" PRIu64 "\n", worker_sum);
    printf("result=%016" PRIx64 "\n", hash);
    return 0;
}
