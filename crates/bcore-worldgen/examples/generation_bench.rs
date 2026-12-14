//! Ordered retained-world workload; hashing is outside the measured generation interval.
use std::time::Instant;

use bcore_core::ChunkPos;
use bcore_worldgen::generation::{ChunkStatus, GenerationWorld};
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    seed: String,
    chunks: Vec<[i32; 2]>,
    warmup: usize,
    measured: usize,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: generation_bench request.json")?;
    let request: Request = serde_json::from_slice(&std::fs::read(path)?)?;
    if request.chunks.is_empty()
        || request.chunks.len() > 64
        || request.warmup > 5
        || !(1..=10).contains(&request.measured)
    {
        return Err("invalid generation benchmark bounds".into());
    }
    let seed = request.seed.parse::<i64>()?;
    let mut samples = Vec::new();
    for batch in 0..request.warmup + request.measured {
        let world = GenerationWorld::new(seed);
        let mut rows = Vec::new();
        for &[x, z] in &request.chunks {
            let start = Instant::now();
            let result = world.generate_to_status(ChunkPos::new(x, z), ChunkStatus::Features)?;
            let elapsed = start.elapsed().as_secs_f64();
            let mut hash = Sha256::new();
            hash.update(format!("{:?}\n{:?}", result.chunk, result.coverage).as_bytes());
            rows.push(serde_json::json!({"chunk": [x, z], "seconds": elapsed,
                "sha256": format!("{:x}", hash.finalize()), "complete": result.coverage.is_complete()}));
        }
        // Revisit retained chunks after later sources have written into neighbours.
        let retained: Vec<_> = request
            .chunks
            .iter()
            .map(|&[x, z]| {
                let chunk = world
                    .chunk_snapshot(ChunkPos::new(x, z))
                    .expect("world mutex")
                    .expect("generated chunk");
                format!("{:x}", Sha256::digest(format!("{chunk:?}").as_bytes()))
            })
            .collect();
        if batch >= request.warmup {
            samples.push(serde_json::json!({"chunks": rows, "retained_sha256": retained}));
        }
    }
    println!(
        "GENERATION_BENCHMARK={}",
        serde_json::json!({
            "schema": 1, "scope": "ordered-features-and-retained-neighbours-v1",
            "minecraft": bcore_registry::MC_VERSION, "registry": bcore_registry::REGISTRY_FINGERPRINT,
            "seed": request.seed, "samples": samples,
            "hash_contract": "Rust Debug of full GeneratedChunk and GenerationCoverage, same source schema only"
        })
    );
    Ok(())
}
