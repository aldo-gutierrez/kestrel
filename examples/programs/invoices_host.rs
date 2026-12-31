use std::io::{self, Write};
use std::thread;

unsafe extern "C" {
    fn kbc_heap_alloc(size: usize) -> *mut std::ffi::c_void;
    fn kbc_heap_free(ptr: *mut std::ffi::c_void) -> i32;
    fn kbc_export_invoice_worker(id: u64, heap: u64, start: u64, end: u64) -> u64;
}

fn fail(message: &str) -> ! {
    eprintln!("invoice host: {message}");
    std::process::exit(1)
}

#[unsafe(no_mangle)]
pub extern "C" fn kbc_host_count() -> u64 {
    if write!(io::stdout(), "Number of invoices [10000]: ").is_err()
        || io::stdout().flush().is_err()
    {
        fail("could not write prompt");
    }
    let mut line = String::new();
    if io::stdin().read_line(&mut line).is_err() {
        fail("could not read invoice count");
    }
    let input = line.trim();
    if input.is_empty() {
        return 10_000;
    }
    let count = input
        .parse::<u64>()
        .unwrap_or_else(|_| fail("invalid invoice count"));
    if count > u64::MAX / 1000 {
        fail("invoice count is too large");
    }
    count
}

#[unsafe(no_mangle)]
pub extern "C" fn kbc_host_alloc(count: u64) -> u64 {
    let size = usize::try_from(count)
        .ok()
        .and_then(|count| count.checked_mul(16))
        .unwrap_or_else(|| fail("invoice heap size overflows"));
    let heap = unsafe { kbc_heap_alloc(size.max(1)) };
    if heap.is_null() {
        fail("could not allocate invoice heap");
    }
    if heap as usize & 31 != 0 {
        fail("invoice heap is misaligned");
    }
    heap as usize as u64
}

#[unsafe(no_mangle)]
pub extern "C" fn kbc_host_progress(id: u64, processed: u64, total: u64) -> u64 {
    u64::from(
        writeln!(
            io::stdout().lock(),
            "worker={id} processed={processed} subtotal_cents={total}"
        )
        .is_ok(),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn kbc_host_run(heap: u64, count: u64) -> u64 {
    if count == 0 {
        return 0;
    }
    let available = thread::available_parallelism()
        .unwrap_or_else(|_| fail("could not determine CPU count"))
        .get();
    let n = usize::try_from(count.min(available as u64))
        .unwrap_or_else(|_| fail("worker count overflows"));
    let mut workers = Vec::new();
    workers
        .try_reserve_exact(n)
        .unwrap_or_else(|_| fail("could not allocate worker state"));
    let base = count / n as u64;
    let extra = count % n as u64;
    for i in 0..n {
        let id = i as u64;
        let start = base * id + id.min(extra);
        let end = start + base + u64::from(id < extra);
        let handle = thread::Builder::new()
            .spawn(move || unsafe { kbc_export_invoice_worker(id, heap, start, end) })
            .unwrap_or_else(|_| fail("could not start worker"));
        workers.push((id, end - start, handle));
    }
    let mut total = 0u64;
    for (id, count, worker) in workers {
        let subtotal = worker.join().unwrap_or_else(|_| fail("worker failed"));
        total = total
            .checked_add(subtotal)
            .unwrap_or_else(|| fail("grand total overflow"));
        if writeln!(
            io::stdout().lock(),
            "worker={id} finished={count} subtotal_cents={subtotal}"
        )
        .is_err()
        {
            fail("could not print worker result");
        }
    }
    total
}

#[unsafe(no_mangle)]
pub extern "C" fn kbc_host_finish(total: u64) -> u64 {
    if std::fs::write("invoice_total.txt", format!("{total}\n")).is_err() {
        fail("could not write invoice_total.txt");
    }
    u64::from(writeln!(io::stdout().lock(), "grand_total_cents={total}").is_ok())
}

#[unsafe(no_mangle)]
pub extern "C" fn kbc_host_free(heap: u64) -> u64 {
    u64::from(unsafe { kbc_heap_free(heap as usize as *mut std::ffi::c_void) } != 0)
}
