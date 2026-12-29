use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;

const WORKER_COUNT: usize = 4;
const JOBS_PER_WORKER: u64 = 256;

thread_local! {
    static WORKER_TLS_SUM: Cell<u64> = const { Cell::new(0) };
}

struct SharedState {
    processed: AtomicU64,
    counter: AtomicU64,
    max_job: AtomicU64,
    exceptions: AtomicU64,
    rethrows: AtomicU64,
}

struct TaggedError {
    tag: u64,
    worker_id: u64,
    job_index: u64,
}

fn transform(worker_id: u64, job_index: u64) -> u64 {
    (worker_id << 32) | job_index
}

fn make_tagged_error(worker_id: u64, job_index: u64) -> Option<TaggedError> {
    (job_index % 97 == 0).then_some(TaggedError {
        tag: 1,
        worker_id,
        job_index,
    })
}

fn handle_tagged_error(shared: &SharedState, error: &TaggedError) -> bool {
    if error.tag != 1 || error.worker_id >= WORKER_COUNT as u64 {
        return false;
    }
    if error.job_index % 194 == 0 {
        shared.rethrows.fetch_add(1, Ordering::SeqCst);
    }
    shared.exceptions.fetch_add(1, Ordering::SeqCst);
    true
}

fn hash_u64(hash: &mut u64, value: u64) {
    for byte in value.to_le_bytes() {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(1_099_511_628_211);
    }
}

fn main() {
    let shared = Arc::new(SharedState {
        processed: AtomicU64::new(0),
        counter: AtomicU64::new(0),
        max_job: AtomicU64::new(0),
        exceptions: AtomicU64::new(0),
        rethrows: AtomicU64::new(0),
    });

    let workers = (0..WORKER_COUNT)
        .map(|worker_id| {
            let shared = Arc::clone(&shared);
            thread::spawn(move || {
                WORKER_TLS_SUM.with(|sum| sum.set(0));
                for job_index in 0..JOBS_PER_WORKER {
                    shared.processed.fetch_add(1, Ordering::SeqCst);
                    if let Some(error) = make_tagged_error(worker_id as u64, job_index) {
                        assert!(handle_tagged_error(&shared, &error));
                        continue;
                    }

                    let value = transform(worker_id as u64, job_index);
                    shared.counter.fetch_add(1, Ordering::SeqCst);
                    WORKER_TLS_SUM.with(|sum| sum.set(sum.get() + value));

                    let mut observed = shared.max_job.load(Ordering::SeqCst);
                    while observed < value {
                        match shared.max_job.compare_exchange_weak(
                            observed,
                            value,
                            Ordering::SeqCst,
                            Ordering::SeqCst,
                        ) {
                            Ok(_) => break,
                            Err(actual) => observed = actual,
                        }
                    }
                }
                std::sync::atomic::fence(Ordering::SeqCst);
                WORKER_TLS_SUM.with(Cell::get)
            })
        })
        .collect::<Vec<_>>();

    let tls_sums = workers
        .into_iter()
        .map(|worker| worker.join().expect("worker thread failed"))
        .collect::<Vec<_>>();
    let worker_sum = tls_sums.iter().copied().sum::<u64>();
    let processed = shared.processed.load(Ordering::SeqCst);
    let exceptions = shared.exceptions.load(Ordering::SeqCst);
    let rethrows = shared.rethrows.load(Ordering::SeqCst);
    let counter = shared.counter.load(Ordering::SeqCst);
    let max_job = shared.max_job.load(Ordering::SeqCst);

    let mut hash = 14_695_981_039_346_656_037u64;
    for value in [processed, exceptions, rethrows, counter, max_job]
        .into_iter()
        .chain(tls_sums.iter().copied())
        .chain([worker_sum])
    {
        hash_u64(&mut hash, value);
    }

    println!("jobs_processed={processed}");
    println!("exceptions_handled={exceptions}");
    println!("rethrows={rethrows}");
    println!("atomic_counter={counter}");
    println!("max_job_id={max_job}");
    println!(
        "tls_sums={}",
        tls_sums
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",")
    );
    println!("worker_sum={worker_sum}");
    println!("result={hash:016x}");
}
