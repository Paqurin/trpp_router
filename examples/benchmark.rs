use std::f64::consts::PI;
use std::time::Instant;

/// 60 unambiguous ASCII glyphs for physical stamping / sexagesimal encoding (0..59)
pub const SEXAGESIMAL_ALPHABET: &[u8; 60] =
b"0123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz+";

/// 13 Consonant Place-of-Articulation Ring (Linear B rows)
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Consonant {
    Null = 0, // ∅
    P = 1,
    T = 2,
    K = 3,
    Q = 4,
    S = 5,
    M = 6,
    N = 7,
    R = 8,
    W = 9,
    J = 10,
    D = 11,
    Z = 12,
}

impl Consonant {
    #[inline(always)]
    pub const fn base_weight(self) -> u32 {
        match self {
            Self::Null => 1,
            Self::P => 80,
            Self::T => 400,
            Self::K => 20,
            Self::Q => 100,
            Self::S => 60,
            Self::M => 40,
            Self::N => 50,
            Self::R => 200,
            Self::W => 6,
            Self::J => 10,
            Self::D => 4,
            Self::Z => 7,
        }
    }
}

/// 5 Vowel Aperture/Backness Ring (Linear B columns)
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Vowel {
    A = 0,
    E = 1,
    I = 2,
    O = 3,
    U = 4,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Syllable {
    pub c: Consonant,
    pub v: Vowel,
}

impl Syllable {
    #[inline(always)]
    pub const fn is_dead_zone(self) -> bool {
        matches!(
            (self.c, self.v),
                 (Consonant::W, Vowel::U)
                 | (Consonant::J, Vowel::I)
                 | (Consonant::J, Vowel::U)
                 | (Consonant::Q, Vowel::U)
                 | (Consonant::Z, Vowel::I)
                 | (Consonant::Z, Vowel::U)
        )
    }
}

#[derive(Copy, Clone, Debug)]
pub struct KeyedTorusPacket {
    pub key_id: u8,
    pub d4_sublattice: [u8; 4],
    pub senary_op: (u8, u8),
    pub theta_deg: f64,
    pub phi_deg: f64,
    pub requires_4d_lift: bool,
    pub mac_22: u32,
    pub mac_27: u32,
    pub namespace_rerouted: bool,
    pub stamp_60: [u8; 6],
}

impl KeyedTorusPacket {
    #[inline(always)]
    pub fn stamp_str(&self) -> &str {
        // SAFETY: stamp_60 is strictly populated from ASCII SEXAGESIMAL_ALPHABET
        unsafe { std::str::from_utf8_unchecked(&self.stamp_60) }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VerifiedStamp {
    pub key_id: u8,
    pub senary_op: (u8, u8),
    pub theta_sector_deg: u16,
    pub phi_sector_deg: u16,
    pub requires_4d_lift: bool,
    pub namespace_rerouted: bool,
    pub mac22_res15: u8,
    pub mac27_res60: u8,
}

const PROTECTED_NAMESPACE: u32 = 26;
const MAX_SYLLABLES: usize = 64;
const MAX_WORD_LEN: usize = 64;

/// Compile-time generator for the exact 126 C(9, 4) sub-lattice combinations
pub const fn generate_keyring_126() -> [[u8; 4]; 126] {
    let mut ring = [[0u8; 4]; 126];
    let mut idx = 0;
    let mut a = 0u8;
    while a < 9 {
        let mut b = a + 1;
        while b < 9 {
            let mut c = b + 1;
            while c < 9 {
                let mut d = c + 1;
                while d < 9 {
                    ring[idx] = [a, b, c, d];
                    idx += 1;
                    d += 1;
                }
                c += 1;
            }
            b += 1;
        }
        a += 1;
    }
    ring
}

pub const KEYRING_126: [[u8; 4]; 126] = generate_keyring_126();

pub struct KeyedTRPPRouter {
    key_id: u8,
    sublattice: [u8; 4],
    lattice_sum: u32,
    lattice_salt: u32,
    c_idx: [u8; 13],
    v_idx: [u8; 5],
    c_sin: [f64; 13],
    c_cos: [f64; 13],
    v_sin: [f64; 5],
    v_cos: [f64; 5],
    sofit_weights: [u32; 13],
}

impl KeyedTRPPRouter {
    pub fn new(key_id: u8) -> Result<Self, &'static str> {
        if key_id >= 126 {
            return Err("key_id must be in range 0..125 (126 total keys)");
        }
        let sublattice = KEYRING_126[key_id as usize];
        let rev_lattice = [sublattice[3], sublattice[2], sublattice[1], sublattice[0]];

        let c_ring = Self::permute_ring_13(sublattice);
        let v_ring = Self::permute_ring_5(rev_lattice);

        let mut c_idx = [0u8; 13];
        let mut c_sin = [0.0f64; 13];
        let mut c_cos = [0.0f64; 13];

        for (pos, &c_val) in c_ring.iter().enumerate() {
            c_idx[c_val as usize] = pos as u8;
            let rad = (pos as f64 / 13.0) * 2.0 * PI;
            c_sin[c_val as usize] = rad.sin();
            c_cos[c_val as usize] = rad.cos();
        }

        let mut v_idx = [0u8; 5];
        let mut v_sin = [0.0f64; 5];
        let mut v_cos = [0.0f64; 5];

        for (pos, &v_val) in v_ring.iter().enumerate() {
            v_idx[v_val as usize] = pos as u8;
            let rad = (pos as f64 / 5.0) * 2.0 * PI;
            v_sin[v_val as usize] = rad.sin();
            v_cos[v_val as usize] = rad.cos();
        }

        let lattice_sum: u32 = sublattice.iter().map(|&x| x as u32).sum();
        let shift = (lattice_sum as usize) % 5;
        let base_sofit = [500u32, 600, 700, 800, 900];
        let mut sofit_weights = [0u32; 13];
        let targets = [
            Consonant::K,
            Consonant::M,
            Consonant::N,
            Consonant::P,
            Consonant::S,
        ];
        for (i, &t) in targets.iter().enumerate() {
            sofit_weights[t as usize] = base_sofit[(i + shift) % 5];
        }
        sofit_weights[Consonant::Z as usize] = sofit_weights[Consonant::S as usize];

        let lattice_salt = sublattice
        .iter()
        .enumerate()
        .map(|(i, &r)| (i as u32 + 1) * (r as u32))
        .sum();

        Ok(Self {
            key_id,
            sublattice,
            lattice_sum,
            lattice_salt,
            c_idx,
            v_idx,
            c_sin,
            c_cos,
            v_sin,
            v_cos,
            sofit_weights,
        })
    }

    fn permute_ring_13(lattice: [u8; 4]) -> [u8; 13] {
        let mut pool = [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let mut pool_len = 13usize;
        let mut out = [0u8; 13];
        let mut acc: u32 = lattice
        .iter()
        .enumerate()
        .map(|(i, &v)| (i as u32 + 1) * (v as u32 + 3))
        .sum();

        for i in 0..13 {
            acc = acc
            .wrapping_mul(31)
            .wrapping_add(lattice[i % 4] as u32)
            .wrapping_add(7);
            let pick = (acc as usize) % pool_len;
            out[i] = pool[pick];
            // Shift left to preserve exact Python list.pop() ordering
            for j in pick..(pool_len - 1) {
                pool[j] = pool[j + 1];
            }
            pool_len -= 1;
        }
        out
    }

    fn permute_ring_5(lattice: [u8; 4]) -> [u8; 5] {
        let mut pool = [0u8, 1, 2, 3, 4];
        let mut pool_len = 5usize;
        let mut out = [0u8; 5];
        let mut acc: u32 = lattice
        .iter()
        .enumerate()
        .map(|(i, &v)| (i as u32 + 1) * (v as u32 + 3))
        .sum();

        for i in 0..5 {
            acc = acc
            .wrapping_mul(31)
            .wrapping_add(lattice[i % 4] as u32)
            .wrapping_add(7);
            let pick = (acc as usize) % pool_len;
            out[i] = pool[pick];
            for j in pick..(pool_len - 1) {
                pool[j] = pool[j + 1];
            }
            pool_len -= 1;
        }
        out
    }

    #[inline(always)]
    fn map_ascii_byte(b: u8) -> Option<u8> {
        let lower = b | 0x20;
        if !lower.is_ascii_lowercase() {
            return None;
        }
        match lower {
            b'b' | b'f' | b'v' => Some(b'p'),
            b'g' | b'c' | b'x' => Some(b'k'),
            b'l' => Some(b'r'),
            b'y' => Some(b'j'),
            b'h' => None,
            other => Some(other),
        }
    }

    #[inline(always)]
    fn byte_to_vowel(b: u8) -> Option<Vowel> {
        match b {
            b'a' => Some(Vowel::A),
            b'e' => Some(Vowel::E),
            b'i' => Some(Vowel::I),
            b'o' => Some(Vowel::O),
            b'u' => Some(Vowel::U),
            _ => None,
        }
    }

    #[inline(always)]
    fn byte_to_consonant(b: u8) -> Option<Consonant> {
        match b {
            b'p' => Some(Consonant::P),
            b't' => Some(Consonant::T),
            b'k' => Some(Consonant::K),
            b'q' => Some(Consonant::Q),
            b's' => Some(Consonant::S),
            b'm' => Some(Consonant::M),
            b'n' => Some(Consonant::N),
            b'r' => Some(Consonant::R),
            b'w' => Some(Consonant::W),
            b'j' => Some(Consonant::J),
            b'd' => Some(Consonant::D),
            b'z' => Some(Consonant::Z),
            _ => None,
        }
    }

    /// Zero-allocation Linear B CV syllabary decomposition
    pub fn normalize_to_cv(
        anchor: &[u8],
        out_buf: &mut [Syllable; MAX_SYLLABLES],
    ) -> (usize, bool) {
        let mut syl_count = 0usize;
        let mut cluster_detected = false;
        let mut word_buf = [0u8; MAX_WORD_LEN];
        let mut w_len = 0usize;

        let mut idx = 0usize;
        while idx <= anchor.len() {
            let b = if idx < anchor.len() { anchor[idx] } else { b' ' };
            idx += 1;

            if b.is_ascii_whitespace() {
                if w_len > 0 {
                    // Strip trailing consonants (Linear B coda drop)
                    while w_len > 0 && Self::byte_to_vowel(word_buf[w_len - 1]).is_none() {
                        w_len -= 1;
                    }
                    let mut i = 0usize;
                    while i < w_len && syl_count < MAX_SYLLABLES {
                        let ch = word_buf[i];
                        if let Some(v) = Self::byte_to_vowel(ch) {
                            out_buf[syl_count] = Syllable {
                                c: Consonant::Null,
                                v,
                            };
                            syl_count += 1;
                            i += 1;
                        } else if let Some(c) = Self::byte_to_consonant(ch) {
                            if i + 1 < w_len {
                                if let Some(next_v) = Self::byte_to_vowel(word_buf[i + 1]) {
                                    out_buf[syl_count] = Syllable { c, v: next_v };
                                    syl_count += 1;
                                    i += 2;
                                    continue;
                                }
                            }
                            // Consonant cluster: insert echo vowel
                            cluster_detected = true;
                            let mut echo_v = Vowel::I;
                            let mut look = i + 1;
                            while look < w_len {
                                if let Some(lv) = Self::byte_to_vowel(word_buf[look]) {
                                    echo_v = lv;
                                    break;
                                }
                                look += 1;
                            }
                            out_buf[syl_count] = Syllable { c, v: echo_v };
                            syl_count += 1;
                            i += 1;
                        } else {
                            i += 1;
                        }
                    }
                    w_len = 0;
                }
            } else if let Some(mapped) = Self::map_ascii_byte(b) {
                if w_len < MAX_WORD_LEN {
                    word_buf[w_len] = mapped;
                    w_len += 1;
                }
            }
        }

        (syl_count, cluster_detected)
    }

    #[inline]
    pub fn encode(&self, senary_op: (u8, u8), anchor: &str) -> KeyedTorusPacket {
        let mut syl_buf = [Syllable {
            c: Consonant::Null,
            v: Vowel::A,
        }; MAX_SYLLABLES];
        let (count, cluster_lift) = Self::normalize_to_cv(anchor.as_bytes(), &mut syl_buf);

        let mut c_sin_sum = 0.0f64;
        let mut c_cos_sum = 0.0f64;
        let mut v_sin_sum = 0.0f64;
        let mut v_cos_sum = 0.0f64;
        let mut dead_zone_hit = false;

        let mut sum_22 = 0u32;
        let mut sum_27 = 0u32;
        let mut rerouted = false;

        for i in 0..count {
            let syl = syl_buf[i];
            if syl.is_dead_zone() {
                dead_zone_hit = true;
            }
            let ci = syl.c as usize;
            let vi = syl.v as usize;

            c_sin_sum += self.c_sin[ci];
            c_cos_sum += self.c_cos[ci];
            v_sin_sum += self.v_sin[vi];
            v_cos_sum += self.v_cos[vi];

            let v_val = (self.v_idx[vi] as u32) + 1;
            let mut base_w = syl.c.base_weight() + v_val + if i == 0 { self.lattice_salt } else { 0 };

            if (sum_22 + base_w) % PROTECTED_NAMESPACE == 0 {
                base_w += 1;
                rerouted = true;
            }

            sum_22 += base_w;

            if i + 1 == count && self.sofit_weights[ci] > 0 {
                sum_27 += self.sofit_weights[ci] + v_val;
            } else {
                sum_27 += base_w;
            }
        }

        let theta_deg = if count == 0 {
            0.0
        } else {
            ((c_sin_sum.atan2(c_cos_sum).to_degrees() + 360.0) % 360.0 * 100.0).round() / 100.0
        };

        let phi_deg = if count == 0 {
            0.0
        } else {
            ((v_sin_sum.atan2(v_cos_sum).to_degrees() + 360.0) % 360.0 * 100.0).round() / 100.0
        };

        let requires_4d_lift = cluster_lift || dead_zone_hit;
        let stamp_60 = self.serialize_stamp(
            senary_op,
            theta_deg,
            phi_deg,
            requires_4d_lift,
            rerouted,
            sum_22,
            sum_27,
        );

        KeyedTorusPacket {
            key_id: self.key_id,
            d4_sublattice: self.sublattice,
            senary_op,
            theta_deg,
            phi_deg,
            requires_4d_lift,
            mac_22: sum_22,
            mac_27: sum_27,
            namespace_rerouted: rerouted,
            stamp_60,
        }
    }

    #[inline]
    fn serialize_stamp(
        &self,
        senary_op: (u8, u8),
                       theta_deg: f64,
                       phi_deg: f64,
                       requires_4d_lift: bool,
                       namespace_rerouted: bool,
                       mac_22: u32,
                       mac_27: u32,
    ) -> [u8; 6] {
        let op_val = ((senary_op.0 % 6) * 6 + (senary_op.1 % 6)) as u32;
        let key_parity = if op_val < 24 {
            ((self.key_id as u32) % 2) * 36
        } else {
            0
        };
        let s0 = (op_val + key_parity) % 60;
        let s1 = ((theta_deg / 6.0).round() as u32) % 60;
        let s2 = ((phi_deg / 6.0).round() as u32) % 60;
        let flags = (if requires_4d_lift { 2u32 } else { 0 })
        + (if namespace_rerouted { 1u32 } else { 0 });
        let s3 = (flags * 15 + (mac_22 % 15)) % 60;
        let s4 = mac_27 % 60;
        let s5 = (s0 + s1 + s2 + s3 + s4 + self.lattice_sum) % 60;

        [
            SEXAGESIMAL_ALPHABET[s0 as usize],
            SEXAGESIMAL_ALPHABET[s1 as usize],
            SEXAGESIMAL_ALPHABET[s2 as usize],
            SEXAGESIMAL_ALPHABET[s3 as usize],
            SEXAGESIMAL_ALPHABET[s4 as usize],
            SEXAGESIMAL_ALPHABET[s5 as usize],
        ]
    }

    pub fn verify_stamp(&self, stamp: &[u8; 6]) -> Result<VerifiedStamp, &'static str> {
        let mut d = [0u32; 6];
        for i in 0..6 {
            let pos = SEXAGESIMAL_ALPHABET
            .iter()
            .position(|&c| c == stamp[i])
            .ok_or("Invalid Base-60 glyph in stamp")?;
            d[i] = pos as u32;
        }

        let expected_s5 = (d[0] + d[1] + d[2] + d[3] + d[4] + self.lattice_sum) % 60;
        if d[5] != expected_s5 {
            return Err("Key mismatch or physical tamper detected");
        }

        let op_raw = (d[0] % 36) as u8;
        let flags = d[3] / 15;

        Ok(VerifiedStamp {
            key_id: self.key_id,
            senary_op: (op_raw / 6, op_raw % 6),
           theta_sector_deg: (d[1] as u16) * 6,
           phi_sector_deg: (d[2] as u16) * 6,
           requires_4d_lift: (flags & 2) != 0,
           namespace_rerouted: (flags & 1) != 0,
           mac22_res15: (d[3] % 15) as u8,
           mac27_res60: d[4] as u8,
        })
    }
}

fn main() {
    let router = KeyedTRPPRouter::new(42).unwrap();
    let anchors = [
        ((0, 1), "Gobekli Tepe"),
        ((1, 2), "Descent of Inanna"),
        ((2, 3), "Darmok and Jalad"),
        ((3, 4), "Tower of Babel"),
        ((4, 5), "Gematria Sofit"),
        ((5, 0), "Poincare Disk"),
    ];

    println!("{:<22} | {:<8} | {:<16} | MAC 22/27", "POINTER", "STAMP60", "TORUS (θ, φ)");
    println!("{}", "-".repeat(66));
    for (op, name) in anchors {
        let pkt = router.encode(op, name);
        println!(
            "[{}.{}] {:<16} | {:<8} | ({:>6.2}°, {:>6.2}°) | {} / {}",
                 op.0,
                 op.1,
                 name,
                 pkt.stamp_str(),
                 pkt.theta_deg,
                 pkt.phi_deg,
                 pkt.mac_22,
                 pkt.mac_27
        );
    }

    // --- THROUGHPUT BENCHMARK (10,000,000 ENCODES) ---
    let iterations: u64 = 10_000_000;
    let mut sink: u64 = 0;
    let start = Instant::now();
    for i in 0..iterations {
        let (op, name) = anchors[(i as usize) % anchors.len()];
        let pkt = router.encode(op, name);
        sink = sink.wrapping_add(pkt.mac_27 as u64);
    }
    let elapsed = start.elapsed();
    let ops_per_sec = (iterations as f64) / elapsed.as_secs_f64();
    let ns_per_op = (elapsed.as_nanos() as f64) / (iterations as f64);

    println!("\n--- RUST RELEASE BENCHMARK ({} OPS) ---", iterations);
    println!("Throughput: {:.2} M encodes/sec ({:.1} ns/op) [sink={}]", ops_per_sec / 1e6, ns_per_op, sink);
}

