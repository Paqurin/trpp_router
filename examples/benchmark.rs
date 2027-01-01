use rayon::prelude::*;
use std::time::Instant;
use trpp_router::{KeyedTRPPRouter, KEYRING_126, ZERO_SEED};

fn main() {
    let threads = rayon::current_num_threads();
    let base_anchors = [
        ((0, 1), "Gobekli Tepe"),
        ((1, 2), "Descent of Inanna"),
        ((2, 3), "Darmok and Jalad"),
        ((3, 4), "Tower of Babel"),
        ((4, 5), "Gematria Sofit"),
        ((5, 0), "Poincare Disk"),
    ];

    let sweep_start = Instant::now();
    let (best_key, spread, unique) = KeyedTRPPRouter::sweep_optimal_key(ZERO_SEED, &base_anchors);
    let sweep_elapsed = sweep_start.elapsed();
    println!(
        "126-Key Rayon Sweep ({} threads): Optimal Key #{} {:?} | Spread: {:.2}° | Unique: {}/{} | Time: {:?}",
             threads, best_key, KEYRING_126[best_key as usize], spread, unique, base_anchors.len(), sweep_elapsed
    );

    let batch_size = 50_000_000usize;
    let workload: Vec<((u8, u8), &str)> = (0..batch_size)
    .map(|i| base_anchors[i % base_anchors.len()])
    .collect();

    let router = KeyedTRPPRouter::new(best_key, ZERO_SEED).unwrap();
    let start = Instant::now();
    let packets = router.encode_batch(&workload);
    let elapsed = start.elapsed();

    let mops = (batch_size as f64) / elapsed.as_secs_f64() / 1e6;
    println!(
        "Rayon Parallel Batch ({}M ops across {} threads): {:.2} M encodes/sec ({:?}) [sample={}]",
             batch_size / 1_000_000,
             threads,
             mops,
             elapsed,
             packets[0].stamp_str()
    );
}
