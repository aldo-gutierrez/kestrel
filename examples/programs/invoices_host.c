#if defined(__linux__)
#define _GNU_SOURCE
#endif
#include <ctype.h>
#include <errno.h>
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#include <windows.h>
#else
#include <pthread.h>
#include <unistd.h>
#if defined(__linux__)
#include <sched.h>
#endif
#endif

extern void *kbc_heap_alloc(size_t size);
extern int kbc_heap_free(void *ptr);
extern uint64_t kbc_export_invoice_worker(uint64_t, uint64_t, uint64_t, uint64_t);

static void fail(const char *message) {
    fprintf(stderr, "invoice host: %s\n", message);
    exit(1);
}

uint64_t kbc_host_count(void) {
    char line[128];
    fputs("Number of invoices [10000]: ", stdout);
    fflush(stdout);
    if (fgets(line, sizeof(line), stdin) == NULL) {
        if (ferror(stdin)) fail("could not read invoice count");
        return 10000;
    }
    if (strchr(line, '\n') == NULL && !feof(stdin)) fail("invoice count is too long");
    char *start = line;
    while (isspace((unsigned char)*start)) ++start;
    if (*start == '\0') return 10000;
    if (*start == '-') fail("invoice count must be nonnegative");
    errno = 0;
    char *end;
    unsigned long long value = strtoull(start, &end, 10);
    if (errno || end == start) fail("invalid invoice count");
    while (isspace((unsigned char)*end)) ++end;
    if (*end != '\0' || value > UINT64_MAX / 1000) fail("invalid or too large invoice count");
    return (uint64_t)value;
}

uint64_t kbc_host_alloc(uint64_t count) {
    if (count > SIZE_MAX / 16) fail("invoice heap size overflows");
    size_t size = (size_t)count * 16;
    void *heap = kbc_heap_alloc(size ? size : 1);
    if (!heap) fail("could not allocate invoice heap");
    if (((uintptr_t)heap & 31u) != 0) fail("invoice heap is misaligned");
    return (uint64_t)(uintptr_t)heap;
}

typedef struct {
    uint64_t id, heap, start, end, total;
} Worker;

#ifdef _WIN32
static DWORD WINAPI run_worker(void *arg) {
#else
static void *run_worker(void *arg) {
#endif
    Worker *worker = arg;
    worker->total = kbc_export_invoice_worker(worker->id, worker->heap, worker->start, worker->end);
#ifdef _WIN32
    return 0;
#else
    return NULL;
#endif
}

uint64_t kbc_host_progress(uint64_t id, uint64_t processed, uint64_t total) {
    return printf("worker=%" PRIu64 " processed=%" PRIu64 " subtotal_cents=%" PRIu64 "\n",
                  id, processed, total) >= 0;
}

uint64_t kbc_host_run(uint64_t heap, uint64_t count) {
    if (count == 0) return 0;
#ifdef _WIN32
    DWORD available = GetActiveProcessorCount(ALL_PROCESSOR_GROUPS);
    if (available == 0) fail("could not determine CPU count");
#elif defined(__linux__)
    cpu_set_t permitted;
    if (sched_getaffinity(0, sizeof(permitted), &permitted) != 0)
        fail("could not determine permitted CPUs");
    int available = CPU_COUNT(&permitted);
    if (available <= 0) fail("no permitted CPUs");
#else
    long available = sysconf(_SC_NPROCESSORS_ONLN);
    if (available <= 0) fail("could not determine CPU count");
#endif
    size_t n = count < (uint64_t)available ? (size_t)count : (size_t)available;
    Worker *workers = calloc(n, sizeof(*workers));
#ifdef _WIN32
    HANDLE *threads = calloc(n, sizeof(*threads));
#else
    pthread_t *threads = calloc(n, sizeof(*threads));
#endif
    if (!workers || !threads) fail("could not allocate worker state");
    uint64_t base = count / n, extra = count % n;
    for (size_t i = 0; i < n; ++i) {
        uint64_t start = base * i + (i < extra ? i : extra);
        workers[i] = (Worker){i, heap, start, start + base + (i < extra), 0};
#ifdef _WIN32
        threads[i] = CreateThread(NULL, 0, run_worker, &workers[i], 0, NULL);
        if (!threads[i]) fail("could not start worker");
#else
        if (pthread_create(&threads[i], NULL, run_worker, &workers[i]) != 0)
            fail("could not start worker");
#endif
    }
    uint64_t total = 0;
    for (size_t i = 0; i < n; ++i) {
#ifdef _WIN32
        if (WaitForSingleObject(threads[i], INFINITE) != WAIT_OBJECT_0 ||
            !CloseHandle(threads[i])) fail("could not join worker");
#else
        if (pthread_join(threads[i], NULL) != 0) fail("could not join worker");
#endif
        if (UINT64_MAX - total < workers[i].total) fail("grand total overflow");
        total += workers[i].total;
        if (printf("worker=%zu finished=%" PRIu64 " subtotal_cents=%" PRIu64 "\n",
                   i, workers[i].end - workers[i].start, workers[i].total) < 0)
            fail("could not print worker result");
    }
    free(threads);
    free(workers);
    return total;
}

uint64_t kbc_host_finish(uint64_t total) {
    FILE *file = fopen("invoice_total.txt", "w");
    if (!file) fail("could not open invoice_total.txt");
    int ok = fprintf(file, "%" PRIu64 "\n", total) >= 0;
    if (fclose(file) != 0 || !ok) fail("could not write invoice_total.txt");
    return printf("grand_total_cents=%" PRIu64 "\n", total) >= 0;
}

uint64_t kbc_host_free(uint64_t heap) {
    return (uint64_t)kbc_heap_free((void *)(uintptr_t)heap);
}
