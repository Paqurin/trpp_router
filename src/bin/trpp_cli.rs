use std::env;
use std::fs;
use trpp_router::{
    HolographicShardEngine, KeyedTRPPRouter, SwarmAttestationEngine, TabletShard, ZERO_SEED,
};

fn parse_hex_seed(hex: &str) -> Result<[u8; 32], &'static str> {
    let clean = hex.trim();
    if clean.len() != 64 {
        return Err("Seed must be exactly 64 hex characters (256 bits)");
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&clean[i * 2..i * 2 + 2], 16)
        .map_err(|_| "Invalid hex character in seed")?;
    }
    Ok(out)
}

fn load_seed_or_default() -> ([u8; 32], u8) {
    if let Ok(content) = fs::read_to_string("trpp_master.seed") {
        let mut seed = ZERO_SEED;
        let mut key_id = 0u8;
        for line in content.lines() {
            if let Some(val) = line.strip_prefix("TRPP_SEED_256=") {
                if let Ok(s) = parse_hex_seed(val) {
                    seed = s;
                }
            } else if let Some(val) = line.strip_prefix("TRPP_OPTIMAL_KEY_ID=") {
                if let Ok(k) = val.trim().parse::<u8>() {
                    key_id = k;
                }
            }
        }
        (seed, key_id)
    } else {
        (ZERO_SEED, 0)
    }
}

fn parse_op(op_str: &str) -> Result<(u8, u8), &'static str> {
    let parts: Vec<&str> = op_str.split('.').collect();
    if parts.len() != 2 {
        return Err("Senary op must be formatted as X.Y (e.g., 0.1)");
    }
    let hi = parts[0].parse::<u8>().map_err(|_| "Invalid senary high digit")?;
    let lo = parts[1].parse::<u8>().map_err(|_| "Invalid senary low digit")?;
    if hi >= 6 || lo >= 6 {
        return Err("Senary digits must be in range 0..5");
    }
    Ok((hi, lo))
}

fn print_usage() {
    eprintln!("TRPP CLI (RFC-0027 + RFC-0028 v0.4.0)");
    eprintln!("Usage:");
    eprintln!("  trpp_cli encode <senary_op> <anchor_phrase>");
    eprintln!("  trpp_cli verify <6_char_stamp60>");
    eprintln!("  trpp_cli split <6_char_stamp60> <k> <n> [epoch_nonce]");
    eprintln!("  trpp_cli recover <shard_hex_1> <shard_hex_2> ...");
    eprintln!("  trpp_cli attest <epoch_index> <entropy_score>");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        print_usage();
        std::process::exit(1);
    }

    let (seed, key_id) = load_seed_or_default();
    let router = KeyedTRPPRouter::new(key_id, seed).unwrap();

    match args[1].as_str() {
        "encode" if args.len() >= 4 => {
            let op = parse_op(&args[2]).unwrap_or_else(|e| {
                eprintln!("Error: {}", e);
                std::process::exit(1);
            });
            let pkt = router.encode(op, &args[3]);
            println!("STAMP60 : {}", pkt.stamp_str());
            println!("KEY_ID  : #{} {:?}", pkt.key_id, pkt.d4_sublattice);
            println!("TORUS   : ({:.2}°, {:.2}°)", pkt.theta_deg, pkt.phi_deg);
            println!("4D_LIFT : {} | REROUTED: {}", pkt.requires_4d_lift, pkt.namespace_rerouted);
            println!("MAC     : 22-Ring={} / 27-Sofit={}", pkt.mac_22, pkt.mac_27);
        }
        "verify" => {
            let stamp_bytes: [u8; 6] = args[2].as_bytes().try_into().unwrap_or_else(|_| {
                eprintln!("Error: STAMP60 must be 6 characters");
                std::process::exit(1);
            });
            match router.verify_stamp(&stamp_bytes) {
                Ok(v) => println!("VALID   : true | Key #{} | Op {}.{} | Sector ({}°, {}°)",
                                  v.key_id, v.senary_op.0, v.senary_op.1, v.theta_sector_deg, v.phi_sector_deg),
                                  Err(e) => {
                                      eprintln!("INVALID : {}", e);
                                      std::process::exit(2);
                                  }
            }
        }
        "split" if args.len() >= 5 => {
            let stamp_bytes: [u8; 6] = args[2].as_bytes().try_into().unwrap_or_else(|_| {
                eprintln!("Error: STAMP60 must be 6 characters");
                std::process::exit(1);
            });
            let k: usize = args[3].parse().unwrap_or(3);
            let n: usize = args[4].parse().unwrap_or(5);
            let nonce: u64 = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(1);
            match HolographicShardEngine::split_stamp(&stamp_bytes, k, n, &seed, nonce) {
                Ok(shards) => {
                    for s in shards {
                        println!("SHARD {:02}: {}", s.x_index, s.to_hex());
                    }
                }
                Err(e) => eprintln!("Error: {}", e),
            }
        }
        "recover" => {
            let shards: Vec<TabletShard> = args[2..]
            .iter()
            .map(|h| {
                TabletShard::from_hex(h).unwrap_or_else(|e| {
                    eprintln!("Shard parse error ({}): {}", h, e);
                    std::process::exit(1);
                })
            })
            .collect();
            match HolographicShardEngine::recover_stamp(&shards) {
                Ok(rec) => println!("RECOVERED STAMP60: {}", std::str::from_utf8(&rec).unwrap()),
                Err(e) => eprintln!("Recovery failed: {}", e),
            }
        }
        "attest" if args.len() >= 4 => {
            let epoch: u8 = args[2].parse().unwrap_or(0);
            let entropy: u8 = args[3].parse().unwrap_or(0);
            let active_kid = SwarmAttestationEngine::advance_epoch_key(key_id, epoch as u64, &seed);
            match SwarmAttestationEngine::create_attest60(epoch, active_kid, 0, entropy, 12, &seed) {
                Ok(frame) => println!(
                    "ATTEST60: {} (Epoch {} | Active Key #{} | Entropy {}/12)",
                                      std::str::from_utf8(&frame).unwrap(),
                                      epoch,
                                      active_kid,
                                      entropy
                ),
                Err(e) => eprintln!("ATTEST FAILED: {}", e),
            }
        }
        _ => {
            print_usage();
            std::process::exit(1);
        }
    }
}
