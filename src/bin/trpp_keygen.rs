use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};
use trpp_router::{KeyedTRPPRouter, KEYRING_126};

/// Compact, zero-dependency Keccak-f[1600] / SHA3-256 sponge for entropy conditioning
struct Keccak256 {
    state: [u64; 25],
    buf: [u8; 136],
    offset: usize,
}

impl Keccak256 {
    const RC: [u64; 24] = [
        0x0000000000000001, 0x0000000000008082, 0x800000000000808a, 0x8000000080008000,
        0x000000000000808b, 0x0000000080000001, 0x8000000080008081, 0x8000000000008009,
        0x000000000000008a, 0x0000000000000088, 0x0000000080008009, 0x000000008000000a,
        0x000000008000808b, 0x800000000000008b, 0x8000000000008089, 0x8000000000008003,
        0x8000000000008002, 0x8000000000000080, 0x000000000000800a, 0x800000008000000a,
        0x8000000080008081, 0x8000000000008080, 0x0000000080000001, 0x8000000080008008,
    ];
    const RHO: [u32; 24] = [
        1, 3, 6, 10, 15, 21, 28, 36, 45, 55, 2, 14, 27, 41, 56, 8, 25, 43, 62, 18, 39, 61, 20, 44,
    ];
    const PI: [usize; 24] = [
        10, 7, 11, 17, 18, 3, 5, 16, 8, 21, 24, 4, 15, 23, 19, 13, 12, 2, 20, 14, 22, 9, 6, 1,
    ];

    fn new() -> Self {
        Self {
            state: [0u64; 25],
            buf: [0u8; 136],
            offset: 0,
        }
    }

    fn keccak_f(&mut self) {
        for &rc in &Self::RC {
            let mut c = [0u64; 5];
            for x in 0..5 {
                c[x] = self.state[x]
                ^ self.state[x + 5]
                ^ self.state[x + 10]
                ^ self.state[x + 15]
                ^ self.state[x + 20];
            }
            for x in 0..5 {
                let d = c[(x + 4) % 5] ^ c[(x + 1) % 5].rotate_left(1);
                for y in 0..5 {
                    self.state[x + 5 * y] ^= d;
                }
            }
            let mut last = self.state[1];
            for i in 0..24 {
                let idx = Self::PI[i];
                let tmp = self.state[idx];
                self.state[idx] = last.rotate_left(Self::RHO[i]);
                last = tmp;
            }
            for y in 0..5 {
                let row = [
                    self.state[5 * y],
                    self.state[1 + 5 * y],
                    self.state[2 + 5 * y],
                    self.state[3 + 5 * y],
                    self.state[4 + 5 * y],
                ];
                for x in 0..5 {
                    self.state[x + 5 * y] = row[x] ^ ((!row[(x + 1) % 5]) & row[(x + 2) % 5]);
                }
            }
            self.state[0] ^= rc;
        }
    }

    fn absorb(&mut self, data: &[u8]) {
        for &b in data {
            self.buf[self.offset] = b;
            self.offset += 1;
            if self.offset == 136 {
                self.xor_block();
                self.keccak_f();
                self.offset = 0;
            }
        }
    }

    fn xor_block(&mut self) {
        for i in 0..17 {
            let w = u64::from_le_bytes(self.buf[i * 8..(i + 1) * 8].try_into().unwrap());
            self.state[i] ^= w;
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        self.buf[self.offset..].fill(0);
        self.buf[self.offset] = 0x06; // SHA3-256 domain separator
        self.buf[135] |= 0x80;
        self.xor_block();
        self.keccak_f();

        let mut out = [0u8; 32];
        for i in 0..4 {
            out[i * 8..(i + 1) * 8].copy_from_slice(&self.state[i].to_le_bytes());
        }
        out
    }
}

fn harvest_os_csprng(sponge: &mut Keccak256) -> usize {
    let mut buf = [0u8; 64];
    if let Ok(mut f) = File::open("/dev/urandom") {
        if f.read_exact(&mut buf).is_ok() {
            sponge.absorb(b"OS_CSPRNG:");
            sponge.absorb(&buf);
            return buf.len();
        }
    }
    0
}

fn harvest_soundcard_noise(sponge: &mut Keccak256) -> usize {
    let mut total = 0usize;
    let mut buf = [0u8; 512];
    // Scan ALSA capture PCM devices (/dev/snd/pcmC*D*c) in non-blocking mode
    if let Ok(entries) = fs::read_dir("/dev/snd") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with("pcm") && name_str.ends_with('c') {
                if let Ok(mut f) = OpenOptions::new()
                    .read(true)
                    .custom_flags(0o4000) // O_NONBLOCK
                    .open(entry.path())
                    {
                        if let Ok(n) = f.read(&mut buf) {
                            if n > 0 {
                                sponge.absorb(b"SND_ADC:");
                                sponge.absorb(&buf[..n]);
                                total += n;
                            }
                        }
                    }
            }
        }
    }
    // Also fold live ALSA/PipeWire hardware interrupt & status counters
    if let Ok(irq) = fs::read("/proc/interrupts") {
        sponge.absorb(b"PROC_IRQ:");
        sponge.absorb(&irq);
        total += 32;
    }
    total
}

fn harvest_mouse_and_timing_jitter(sponge: &mut Keccak256, window_ms: u64) -> usize {
    let mut events = 0usize;
    let start = Instant::now();
    let deadline = Duration::from_millis(window_ms);

    let mut mouse_file = OpenOptions::new()
    .read(true)
    .custom_flags(0o4000) // O_NONBLOCK
    .open("/dev/input/mice")
    .ok();

    if mouse_file.is_some() {
        println!("[*] Move your mouse for {} ms to mix physical HID jitter...", window_ms);
    }

    let mut m_buf = [0u8; 32];
    while start.elapsed() < deadline {
        let t0 = Instant::now();
        // Mix high-resolution clock delta
        let delta = t0.duration_since(start).as_nanos() as u64;
        sponge.absorb(&delta.to_le_bytes());

        if let Some(ref mut mf) = mouse_file {
            if let Ok(n) = mf.read(&mut m_buf) {
                if n > 0 {
                    sponge.absorb(b"MOUSE_HID:");
                    sponge.absorb(&m_buf[..n]);
                    events += n;
                }
            }
        }
        std::thread::yield_now();
    }
    events
}

fn main() {
    let mut sponge = Keccak256::new();

    let csprng_bytes = harvest_os_csprng(&mut sponge);
    let snd_bytes = harvest_soundcard_noise(&mut sponge);
    let mouse_bytes = harvest_mouse_and_timing_jitter(&mut sponge, 1200);

    let master_seed = sponge.finalize();
    let hex_seed: String = master_seed.iter().map(|b| format!("{:02x}", b)).collect();

    // Select optimal sub-lattice key_id under this freshly minted 256-bit seed
    let test_anchors = [
        ((0, 1), "Gobekli Tepe"),
        ((1, 2), "Descent of Inanna"),
        ((2, 3), "Darmok and Jalad"),
        ((3, 4), "Tower of Babel"),
        ((4, 5), "Gematria Sofit"),
        ((5, 0), "Poincare Disk"),
    ];
    let (best_kid, spread, _) = KeyedTRPPRouter::sweep_optimal_key(master_seed, &test_anchors);

    println!("\n=== TRPP COLD-STORAGE KEYGEN COMPLETE ===");
    println!("Entropy Sources : CSPRNG={}B | Audio/IRQ={}B | Mouse/Clock={}B", csprng_bytes, snd_bytes, mouse_bytes);
    println!("Master Seed (256): {}", hex_seed);
    println!("Optimal Key ID   : #{} (D4 Sub-Lattice {:?} | Spread: {:.2}°)", best_kid, KEYRING_126[best_kid as usize], spread);

    // Write air-gapped seed file (chmod 600 on Unix)
    if let Ok(mut out) = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open("trpp_master.seed")
        {
            let _ = writeln!(out, "TRPP_SEED_256={}", hex_seed);
            let _ = writeln!(out, "TRPP_OPTIMAL_KEY_ID={}", best_kid);
            println!("Saved offline key: ./trpp_master.seed (mode 0600)");
        }
}

