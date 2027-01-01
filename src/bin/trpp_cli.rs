
use std::env;
use std::fs;
use trpp_router::{KeyedTRPPRouter, ZERO_SEED};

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

fn load_seed_file(path: &str) -> Result<([u8; 32], u8), String> {
    let content = fs::read_to_string(path).map_err(|e| format!("Failed to read {}: {}", path, e))?;
    let mut seed = ZERO_SEED;
    let mut key_id = 0u8;
    for line in content.lines() {
        if let Some(val) = line.strip_prefix("TRPP_SEED_256=") {
            seed = parse_hex_seed(val).map_err(|e| e.to_string())?;
        } else if let Some(val) = line.strip_prefix("TRPP_OPTIMAL_KEY_ID=") {
            key_id = val.trim().parse::<u8>().map_err(|_| "Invalid key_id in seed file")?;
        }
    }
    Ok((seed, key_id))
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
    eprintln!("TRPP CLI (RFC-0027 v0.3.0)");
    eprintln!("Usage:");
    eprintln!("  trpp_cli encode <senary_op> <anchor_phrase> [seed_file]");
    eprintln!("  trpp_cli verify <6_char_stamp60> [seed_file]");
    eprintln!("  (If [seed_file] is omitted, defaults to ./trpp_master.seed or ZERO_SEED)");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        print_usage();
        std::process::exit(1);
    }

    let mode = args[1].as_str();
    let seed_path = match mode {
        "encode" if args.len() >= 5 => Some(args[4].as_str()),
        "verify" if args.len() >= 4 => Some(args[3].as_str()),
        _ if fs::metadata("trpp_master.seed").is_ok() => Some("trpp_master.seed"),
        _ => None,
    };

    let (seed, key_id) = match seed_path {
        Some(p) => load_seed_file(p).unwrap_or_else(|err| {
            eprintln!("Error: {}", err);
            std::process::exit(1);
        }),
        None => (ZERO_SEED, 0),
    };

    let router = KeyedTRPPRouter::new(key_id, seed).unwrap();

    match mode {
        "encode" => {
            if args.len() < 4 {
                print_usage();
                std::process::exit(1);
            }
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
                eprintln!("Error: STAMP60 must be exactly 6 characters");
                std::process::exit(1);
            });
            match router.verify_stamp(&stamp_bytes) {
                Ok(v) => {
                    println!("VALID   : true (Key #{})", v.key_id);
                    println!("SENARY  : {}.{}", v.senary_op.0, v.senary_op.1);
                    println!("SECTOR  : ({}°, {}°)", v.theta_sector_deg, v.phi_sector_deg);
                    println!("4D_LIFT : {} | REROUTED: {}", v.requires_4d_lift, v.namespace_rerouted);
                    println!("RESIDUE : MAC22_mod15={} | MAC27_mod60={}", v.mac22_res15, v.mac27_res60);
                }
                Err(e) => {
                    eprintln!("INVALID : {}", e);
                    std::process::exit(2);
                }
            }
        }
        _ => {
            print_usage();
            std::process::exit(1);
        }
    }
}
