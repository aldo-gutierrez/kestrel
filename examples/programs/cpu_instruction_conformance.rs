fn main() {
    let lhs = [2i8; 32];
    let rhs = [3i8; 32];
    let table = [10i32, 20, 30, 40, 50, 60, 70, 80];
    let mut dot_sum = 0i64;
    let mut gather_sum = 0i64;
    for lane in 0..8 {
        for byte in 0..4 {
            dot_sum += i64::from(lhs[lane * 4 + byte]) * i64::from(rhs[lane * 4 + byte]);
        }
        gather_sum += i64::from(table[lane]);
    }
    println!("result={:016x}", 42u64 + dot_sum as u64 + gather_sum as u64);
}
