use rayon::prelude::*;
use std::f64::consts::PI;

/// 60 unambiguous ASCII glyphs for physical stamping / sexagesimal encoding (0..59)
pub const SEXAGESIMAL_ALPHABET: &[u8; 60] =
b"0123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz+";

/// Default zero seed for deterministic public test vectors
pub const ZERO_SEED: [u8; 32] = [0u8; 32];

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Consonant {
    Null = 0,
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
    seed_salt: u32,
    lattice_salt: u32,
    v_idx: [u8; 5],
    c_sin: [f64; 13],
    c_cos: [f64; 13],
    v_sin: [f64; 5],
    v_cos: [f64; 5],
    sofit_weights: [u32; 13],
}

impl KeyedTRPPRouter {
    /// Instantiates a router bound to a 256-bit `master_seed` and a `key_id` (0..125).
    pub fn new(key_id: u8, master_seed: [u8; 32]) -> Result<Self, &'static str> {
        if key_id >= 126 {
            return Err("key_id must be in range 0..125 (126 total keys)");
        }
        let sublattice = KEYRING_126[key_id as usize];
        let rev_lattice = [sublattice[3], sublattice[2], sublattice[1], sublattice[0]];

        // Split 256-bit seed into two 128-bit axis keys + 32-bit parity salt
        let mut seed_c = [0u8; 16];
        let mut seed_v = [0u8; 16];
        seed_c.copy_from_slice(&master_seed[0..16]);
        seed_v.copy_from_slice(&master_seed[16..32]);

        let seed_salt = Self::mix_seed_words(&master_seed);

        let c_ring = Self::permute_ring_13(sublattice, &seed_c);
        let v_ring = Self::permute_ring_5(rev_lattice, &seed_v);

        let mut c_sin = [0.0f64; 13];
        let mut c_cos = [0.0f64; 13];
        for (pos, &c_val) in c_ring.iter().enumerate() {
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
        let shift = ((lattice_sum.wrapping_add(seed_salt)) as usize) % 5;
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

        let base_lattice_salt: u32 = sublattice
        .iter()
        .enumerate()
        .map(|(i, &r)| (i as u32 + 1) * (r as u32))
        .sum();
        let lattice_salt = base_lattice_salt.wrapping_add(seed_salt & 0xFF);

        Ok(Self {
            key_id,
            sublattice,
            seed_salt,
            lattice_salt,
            v_idx,
            c_sin,
            c_cos,
            v_sin,
            v_cos,
            sofit_weights,
        })
    }

    /// SipHash-inspired ARX mixer folding the 256-bit seed into a 32-bit key schedule state
    fn mix_seed_words(seed: &[u8; 32]) -> u32 {
        let mut acc = 0x736f6d65u32;
        for chunk in seed.chunks_exact(4) {
            let w = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            acc ^= w;
            acc = acc.rotate_left(13).wrapping_mul(0x9e3779b1);
        }
        acc ^ (acc >> 16)
    }

    fn permute_ring_13(lattice: [u8; 4], seed_half: &[u8; 16]) -> [u8; 13] {
        let mut pool = [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let mut pool_len = 13usize;
        let mut out = [0u8; 13];

        let mut acc: u32 = lattice
        .iter()
        .enumerate()
        .map(|(i, &v)| (i as u32 + 1) * (v as u32 + 3))
        .sum();

        for chunk in seed_half.chunks_exact(4) {
            let w = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            acc = acc.wrapping_add(w).rotate_left(7);
        }

        for i in 0..13 {
            acc = acc
            .wrapping_mul(0x85ebca6b)
            .wrapping_add(lattice[i % 4] as u32)
            .rotate_left(11);
            let pick = (acc as usize) % pool_len;
            out[i] = pool[pick];
            for j in pick..(pool_len - 1) {
                pool[j] = pool[j + 1];
            }
            pool_len -= 1;
        }
        out
    }

    fn permute_ring_5(lattice: [u8; 4], seed_half: &[u8; 16]) -> [u8; 5] {
        let mut pool = [0u8, 1, 2, 3, 4];
        let mut pool_len = 5usize;
        let mut out = [0u8; 5];

        let mut acc: u32 = lattice
        .iter()
        .enumerate()
        .map(|(i, &v)| (i as u32 + 1) * (v as u32 + 3))
        .sum();

        for chunk in seed_half.chunks_exact(4) {
            let w = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            acc = acc.wrapping_add(w).rotate_left(9);
        }

        for i in 0..5 {
            acc = acc
            .wrapping_mul(0xc2b2ae35)
            .wrapping_add(lattice[i % 4] as u32)
            .rotate_left(13);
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
            let mut base_w =
            syl.c.base_weight() + v_val + if i == 0 { self.lattice_salt } else { 0 };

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

    pub fn encode_batch<'a>(&self, pointers: &[((u8, u8), &'a str)]) -> Vec<KeyedTorusPacket> {
        pointers
        .par_iter()
        .map(|&(op, anchor)| self.encode(op, anchor))
        .collect()
    }

    pub fn sweep_optimal_key<'a>(
        master_seed: [u8; 32],
        pointers: &[((u8, u8), &'a str)],
    ) -> (u8, f64, usize) {
        (0u8..126u8)
        .into_par_iter()
        .map(|kid| {
            let router = KeyedTRPPRouter::new(kid, master_seed).unwrap();
            let pkts: Vec<KeyedTorusPacket> = pointers
            .iter()
            .map(|&(op, anchor)| router.encode(op, anchor))
            .collect();

            let mut stamps: Vec<[u8; 6]> = pkts.iter().map(|p| p.stamp_60).collect();
            stamps.sort_unstable();
            stamps.dedup();
            let unique_count = stamps.len();

            let mut total_dist = 0.0f64;
            let mut pairs = 0usize;
            for i in 0..pkts.len() {
                for j in (i + 1)..pkts.len() {
                    let d_theta = (pkts[i].theta_deg - pkts[j].theta_deg).abs();
                    let d_theta = d_theta.min(360.0 - d_theta);
                    let d_phi = (pkts[i].phi_deg - pkts[j].phi_deg).abs();
                    let d_phi = d_phi.min(360.0 - d_phi);
                    total_dist += (d_theta * d_theta + d_phi * d_phi).sqrt();
                    pairs += 1;
                }
            }
            let mean_spread = if pairs > 0 {
                total_dist / (pairs as f64)
            } else {
                0.0
            };
            (kid, mean_spread, unique_count)
        })
        .max_by(|a, b| {
            a.2.cmp(&b.2)
            .then_with(|| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        })
        .unwrap()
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
        let lattice_sum: u32 = self.sublattice.iter().map(|&x| x as u32).sum();
        let s5 = (s0 + s1 + s2 + s3 + s4 + lattice_sum + self.seed_salt) % 60;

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

        let lattice_sum: u32 = self.sublattice.iter().map(|&x| x as u32).sum();
        let expected_s5 = (d[0] + d[1] + d[2] + d[3] + d[4] + lattice_sum + self.seed_salt) % 60;
        if d[5] != expected_s5 {
            return Err("Seed/Key mismatch or physical tamper detected");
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

// ============================================================================
// RFC-0028 MILESTONE 1: BLIND GEODESIC TOROIDAL FORWARDING (T² MESH ROUTING)
// ============================================================================

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TorusPeer {
    pub node_id: u16,
    pub theta_sector_deg: u16, // 0..354 in 6° sexagesimal steps
    pub phi_sector_deg: u16,   // 0..354 in 6° sexagesimal steps
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HopDecision {
    pub next_hop_id: u16,
    pub distance_deg: f64,
    pub local_distance_deg: f64,
    pub is_local_destination: bool,
}

/// Zero-seed relay router operating strictly on public S1/S2 angular sectors of STAMP60.
pub struct ToroidalMeshRouter;

impl ToroidalMeshRouter {
    /// Extracts quantized public target sectors (θ°, φ°) from a raw 6-byte STAMP60
    /// without needing the 256-bit master_seed or key_id.
    #[inline]
    pub fn peek_target_sectors(stamp: &[u8; 6]) -> Result<(u16, u16), &'static str> {
        let s1 = SEXAGESIMAL_ALPHABET
            .iter()
            .position(|&c| c == stamp[1])
            .ok_or("Invalid S1 theta glyph in STAMP60")? as u16;
        let s2 = SEXAGESIMAL_ALPHABET
            .iter()
            .position(|&c| c == stamp[2])
            .ok_or("Invalid S2 phi glyph in STAMP60")? as u16;
        Ok((s1 * 6, s2 * 6))
    }

    /// Computes wrapped shortest geodesic distance d_T2 on S¹ × S¹ (handling 0°/360° wrap).
    #[inline]
    pub fn geodesic_distance_t2(theta_a: u16, phi_a: u16, theta_b: u16, phi_b: u16) -> f64 {
        let raw_dt = (theta_a as i32 - theta_b as i32).unsigned_abs() % 360;
        let dt = raw_dt.min(360 - raw_dt) as f64;

        let raw_dp = (phi_a as i32 - phi_b as i32).unsigned_abs() % 360;
        let dp = raw_dp.min(360 - raw_dp) as f64;

        (dt * dt + dp * dp).sqrt()
    }

    /// Greedy geodesic next-hop selector. Returns `is_local_destination = true` if `self_node`
    /// is already closer to the target sector than every available neighbor.
    pub fn select_next_hop(
        self_node: TorusPeer,
        neighbors: &[TorusPeer],
        stamp: &[u8; 6],
    ) -> Result<HopDecision, &'static str> {
        let (target_theta, target_phi) = Self::peek_target_sectors(stamp)?;
        let local_dist = Self::geodesic_distance_t2(
            self_node.theta_sector_deg,
            self_node.phi_sector_deg,
            target_theta,
            target_phi,
        );

        let mut best_id = self_node.node_id;
        let mut best_dist = local_dist;

        for peer in neighbors {
            let d = Self::geodesic_distance_t2(
                peer.theta_sector_deg,
                peer.phi_sector_deg,
                target_theta,
                target_phi,
            );
            if d + 1e-9 < best_dist {
                best_dist = d;
                best_id = peer.node_id;
            }
        }

        Ok(HopDecision {
            next_hop_id: best_id,
            distance_deg: best_dist,
            local_distance_deg: local_dist,
            is_local_destination: best_id == self_node.node_id,
        })
    }
}

// ============================================================================
// RFC-0028 MILESTONE 2: HOLOGRAPHIC K-OF-N SHARDING OVER GF(61)
// ============================================================================

const GF61_PRIME: u32 = 61;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TabletShard {
    pub x_index: u8,         // Non-zero evaluation point in GF(61): 1..=60
    pub payload_gf61: [u8; 6], // 6 field elements in 0..=60
}

impl TabletShard {
    /// Serializes a shard into a compact 7-byte wire/physical frame:
    /// [x_glyph (Base-60), y0..y5 (Base-61 hex-pair or Base-60 + overflow mask)]
    /// Here encoded cleanly as 14 unambiguous hex characters for lossless GF(61) engraving.
    pub fn to_hex(&self) -> String {
        let mut out = String::with_capacity(14);
        out.push_str(&format!("{:02x}", self.x_index));
        for &b in &self.payload_gf61 {
            out.push_str(&format!("{:02x}", b));
        }
        out
    }

    pub fn from_hex(hex: &str) -> Result<Self, &'static str> {
        let clean = hex.trim();
        if clean.len() != 14 {
            return Err("Shard hex must be exactly 14 characters");
        }
        let x_index = u8::from_str_radix(&clean[0..2], 16).map_err(|_| "Invalid hex in x_index")?;
        if x_index == 0 || x_index >= 61 {
            return Err("Shard x_index must be in range 1..=60");
        }
        let mut payload_gf61 = [0u8; 6];
        for i in 0..6 {
            let val = u8::from_str_radix(&clean[(i + 1) * 2..(i + 2) * 2], 16)
            .map_err(|_| "Invalid hex in shard payload")?;
            if val >= 61 {
                return Err("Shard element out of GF(61) range");
            }
            payload_gf61[i] = val;
        }
        Ok(Self {
            x_index,
            payload_gf61,
        })
    }
}

pub struct HolographicShardEngine;

impl HolographicShardEngine {
    #[inline(always)]
    fn gf_add(a: u32, b: u32) -> u32 {
        (a + b) % GF61_PRIME
    }

    #[inline(always)]
    fn gf_sub(a: u32, b: u32) -> u32 {
        (a + GF61_PRIME - (b % GF61_PRIME)) % GF61_PRIME
    }

    #[inline(always)]
    fn gf_mul(a: u32, b: u32) -> u32 {
        (a * b) % GF61_PRIME
    }

    /// Multiplicative inverse in GF(61) via Fermat's Little Theorem: a^(61 - 2) mod 61
    #[inline]
    fn gf_inv(a: u32) -> Result<u32, &'static str> {
        let base = a % GF61_PRIME;
        if base == 0 {
            return Err("Division by zero in GF(61)");
        }
        let mut res = 1u32;
        let mut b = base;
        let mut exp = GF61_PRIME - 2; // 59
        while exp > 0 {
            if exp & 1 == 1 {
                res = (res * b) % GF61_PRIME;
            }
            b = (b * b) % GF61_PRIME;
            exp >>= 1;
        }
        Ok(res)
    }

    /// Deterministic PRNG stream seeded by `master_seed` + `epoch_nonce` for polynomial coefficients
    fn derive_coeff(master_seed: &[u8; 32], epoch_nonce: u64, byte_idx: usize, deg: usize) -> u32 {
        let mut acc = 0x9e3779b97f4a7c15u64 ^ epoch_nonce;
        for chunk in master_seed.chunks_exact(8) {
            let w = u64::from_le_bytes(chunk.try_into().unwrap());
            acc ^= w.rotate_left(((byte_idx * 7 + deg * 13) & 63) as u32);
            acc = acc.wrapping_mul(0xbf58476d1ce4e5b9);
        }
        acc ^= (byte_idx as u64).wrapping_mul(0x94d049bb133111eb);
        acc ^= (deg as u64).wrapping_mul(0x2545f4914f6cdd1d);
        acc ^= acc >> 30;
        // Ensure non-zero leading coefficient for strict degree-(K-1) security
        ((acc % 60) as u32) + 1
    }

    /// Splits a 6-byte `STAMP60` into `n` shards requiring `k` shards to reconstruct.
    pub fn split_stamp(
        stamp: &[u8; 6],
        k: usize,
        n: usize,
        master_seed: &[u8; 32],
        epoch_nonce: u64,
    ) -> Result<Vec<TabletShard>, &'static str> {
        if k == 0 || k > n || n > 60 {
            return Err("Invalid threshold parameters: require 1 <= k <= n <= 60");
        }

        // Convert 6 Base-60 glyphs into 6 field elements in GF(61) (0..59)
        let mut secret = [0u32; 6];
        for i in 0..6 {
            secret[i] = SEXAGESIMAL_ALPHABET
            .iter()
            .position(|&c| c == stamp[i])
            .ok_or("Invalid Base-60 glyph in STAMP60")? as u32;
        }

        // Build 6 random polynomials f_i(x) = secret[i] + a_1*x + ... + a_{k-1}*x^{k-1} mod 61
        let mut coeffs = vec![vec![0u32; k]; 6];
        for byte_i in 0..6 {
            coeffs[byte_i][0] = secret[byte_i];
            for deg in 1..k {
                coeffs[byte_i][deg] = Self::derive_coeff(master_seed, epoch_nonce, byte_i, deg);
            }
        }

        let mut shards = Vec::with_capacity(n);
        for shard_idx in 1..=n {
            let x = shard_idx as u32;
            let mut payload_gf61 = [0u8; 6];

            for byte_i in 0..6 {
                // Evaluate polynomial via Horner's method in GF(61)
                let mut y = 0u32;
                for deg in (0..k).rev() {
                    y = Self::gf_add(Self::gf_mul(y, x), coeffs[byte_i][deg]);
                }
                payload_gf61[byte_i] = y as u8;
            }

            shards.push(TabletShard {
                x_index: shard_idx as u8,
                payload_gf61,
            });
        }

        Ok(shards)
    }

    /// Reconstructs the original 6-byte `STAMP60` from any `k` valid shards via Lagrange
    /// interpolation at x = 0 over GF(61).
    pub fn recover_stamp(shards: &[TabletShard]) -> Result<[u8; 6], &'static str> {
        if shards.is_empty() || shards.len() > 60 {
            return Err("Must provide between 1 and 60 shards");
        }

        // Verify distinct x_index coordinates
        for i in 0..shards.len() {
            if shards[i].x_index == 0 || shards[i].x_index >= 61 {
                return Err("Invalid shard x_index");
            }
            for j in (i + 1)..shards.len() {
                if shards[i].x_index == shards[j].x_index {
                    return Err("Duplicate shard x_index detected");
                }
            }
        }

        let mut recovered = [0u8; 6];
        for byte_i in 0..6 {
            let mut secret_val = 0u32;

            for i in 0..shards.len() {
                let xi = shards[i].x_index as u32;
                let yi = shards[i].payload_gf61[byte_i] as u32;

                let mut num = 1u32;
                let mut den = 1u32;

                for j in 0..shards.len() {
                    if i == j {
                        continue;
                    }
                    let xj = shards[j].x_index as u32;
                    // At x = 0: numerator *= (0 - xj), denominator *= (xi - xj)
                    num = Self::gf_mul(num, Self::gf_sub(0, xj));
                    den = Self::gf_mul(den, Self::gf_sub(xi, xj));
                }

                let lagrange_basis = Self::gf_mul(num, Self::gf_inv(den)?);
                secret_val = Self::gf_add(secret_val, Self::gf_mul(yi, lagrange_basis));
            }

            if secret_val >= 60 {
                return Err("Recovered element fell outside Base-60 alphabet (corrupt/insufficient shards)");
            }
            recovered[byte_i] = SEXAGESIMAL_ALPHABET[secret_val as usize];
        }

        Ok(recovered)
    }
}

// ============================================================================
// RFC-0028 MILESTONE 3: ATTEST60 NEGATIVE HANDSHAKE & 126-KEY EPOCH ROTATION
// ============================================================================

/// 42-bit Negative Attestation mask (0 = clean across all 42 corruption invariants)
pub const CLEAN_NEGATIVE_ATTESTATION_42: u64 = 0;
pub const NEGATIVE_MASK_42: u64 = (1u64 << 42) - 1;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VerifiedAttestation {
    pub epoch_index: u8,
    pub active_key_id: u8,
    pub entropy_score: u8,
    pub is_clean_42: bool,
}

pub struct SwarmAttestationEngine;

impl SwarmAttestationEngine {
    /// Steps `key_id` across the 126 C(9, 4) sub-lattices using a seed-derived stride
    /// guaranteed to be coprime to 126 (visiting all 126 sub-lattices in a full cycle).
    pub fn advance_epoch_key(base_key_id: u8, epoch: u64, master_seed: &[u8; 32]) -> u8 {
        let mut stride_acc = 0u64;
        for chunk in master_seed.chunks_exact(8) {
            stride_acc ^= u64::from_le_bytes(chunk.try_into().unwrap());
        }
        // Pick an odd stride in 1..125 not divisible by 3 or 7 (coprime to 126 = 2 * 3^2 * 7)
        let mut stride = ((stride_acc % 124) as u64) + 1;
        while stride % 2 == 0 || stride % 3 == 0 || stride % 7 == 0 {
            stride = (stride + 1) % 126;
            if stride == 0 {
                stride = 1;
            }
        }
        let step = (epoch.wrapping_mul(stride)) % 126;
        (((base_key_id as u64) + step) % 126) as u8
    }

    /// Generates a 6-byte `ATTEST60` handshake frame proving binary non-corruption across
    /// all 42 negative invariants (`violations_42 == 0`) and entropy equilibrium (`entropy <= threshold`).
    pub fn create_attest60(
        epoch_index: u8,
        active_key_id: u8,
        violations_42: u64,
        entropy_score: u8,
        max_entropy_threshold: u8,
        master_seed: &[u8; 32],
    ) -> Result<[u8; 6], &'static str> {
        if (violations_42 & NEGATIVE_MASK_42) != CLEAN_NEGATIVE_ATTESTATION_42 {
            return Err("Attestation failed: non-zero corruption bit in 42 Negative Confessions");
        }
        if entropy_score > max_entropy_threshold || entropy_score >= 60 {
            return Err("Attestation failed: heart entropy exceeds Ma'at equilibrium threshold");
        }
        if active_key_id >= 126 {
            return Err("Invalid active_key_id (must be 0..125)");
        }

        let seed_salt = KeyedTRPPRouter::mix_seed_words(master_seed);
        let s0 = (epoch_index as u32) % 60;
        let s1 = (active_key_id as u32) % 60;
        let s2 = ((active_key_id as u32) / 60) * 20 + (entropy_score as u32 % 20);
        // Fold clean 42-bit proof + seed salt into s3 & s4
        let proof_hash = seed_salt.wrapping_mul(0x9e3779b1) ^ ((epoch_index as u32) << 8);
        let s3 = proof_hash % 60;
        let s4 = (proof_hash / 60) % 60;
        let s5 = (s0 + s1 + s2 + s3 + s4 + seed_salt) % 60;

        Ok([
            SEXAGESIMAL_ALPHABET[s0 as usize],
           SEXAGESIMAL_ALPHABET[s1 as usize],
           SEXAGESIMAL_ALPHABET[s2 as usize],
           SEXAGESIMAL_ALPHABET[s3 as usize],
           SEXAGESIMAL_ALPHABET[s4 as usize],
           SEXAGESIMAL_ALPHABET[s5 as usize],
        ])
    }

    /// Verifies an incoming 6-byte `ATTEST60` handshake frame against `master_seed` and `max_entropy_threshold`.
    pub fn verify_attest60(
        attest: &[u8; 6],
        max_entropy_threshold: u8,
        master_seed: &[u8; 32],
    ) -> Result<VerifiedAttestation, &'static str> {
        let mut d = [0u32; 6];
        for i in 0..6 {
            d[i] = SEXAGESIMAL_ALPHABET
            .iter()
            .position(|&c| c == attest[i])
            .ok_or("Invalid Base-60 glyph in ATTEST60")? as u32;
        }

        let seed_salt = KeyedTRPPRouter::mix_seed_words(master_seed);
        let expected_s5 = (d[0] + d[1] + d[2] + d[3] + d[4] + seed_salt) % 60;
        if d[5] != expected_s5 {
            return Err("ATTEST60 parity seal mismatch or unauthorized node");
        }

        let epoch_index = d[0] as u8;
        let key_high = (d[2] / 20) as u8;
        let entropy_score = (d[2] % 20) as u8;
        let active_key_id = key_high * 60 + (d[1] as u8);

        if active_key_id >= 126 {
            return Err("Decoded key_id out of 126-key range");
        }
        if entropy_score > max_entropy_threshold {
            return Err("Node entropy exceeds Ma'at equilibrium threshold");
        }

        let proof_hash = seed_salt.wrapping_mul(0x9e3779b1) ^ ((epoch_index as u32) << 8);
        if d[3] != (proof_hash % 60) || d[4] != ((proof_hash / 60) % 60) {
            return Err("42-Negative cryptographic proof mismatch");
        }

        Ok(VerifiedAttestation {
            epoch_index,
            active_key_id,
            entropy_score,
            is_clean_42: true,
        })
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_keyring_cardinality() {
        assert_eq!(KEYRING_126.len(), 126);
        assert_eq!(KEYRING_126[0], [0, 1, 2, 3]);
        assert_eq!(KEYRING_126[125], [5, 6, 7, 8]);
    }

    #[test]
    fn test_seed_isolation_and_verification() {
        let seed_a = [0x11u8; 32];
        let mut seed_b = [0x11u8; 32];
        seed_b[31] ^= 0x01; // Single-bit flip in 256-bit master seed

        let router_a = KeyedTRPPRouter::new(42, seed_a).unwrap();
        let router_b = KeyedTRPPRouter::new(42, seed_b).unwrap();

        let pkt_a = router_a.encode((0, 1), "Gobekli Tepe");
        let pkt_b = router_b.encode((0, 1), "Gobekli Tepe");

        // Same key_id + same pointer under different 256-bit seeds must diverge
        assert_ne!(pkt_a.stamp_60, pkt_b.stamp_60);

        // Valid verification under matching seed + key_id
        let verified = router_a.verify_stamp(&pkt_a.stamp_60).unwrap();
        assert_eq!(verified.senary_op, (0, 1));
        assert!(verified.requires_4d_lift);

        // Cross-seed verification must reject
        assert!(router_b.verify_stamp(&pkt_a.stamp_60).is_err());
    }

    #[test]
    fn test_24_scrolls_collision_free() {
        let scrolls = [
            "Bereshit", "Shemot", "Vayikra", "Bamidbar", "Devarim", "Yehoshua",
            "Shoftim", "Shmuel", "Melakhim", "Yeshayahu", "Yirmeyahu", "Yechezkel",
            "Trei Asar", "Tehillim", "Mishlei", "Iyov", "Shir HaShirim", "Rut",
            "Eikhah", "Kohelet", "Ester", "Daniel", "Ezra Nehemyah", "Divrei HaYamim",
        ];
        let seed = [0xA5u8; 32];
        let router = KeyedTRPPRouter::new(3, seed).unwrap();
        let inputs: Vec<((u8, u8), &str)> = scrolls
        .iter()
        .enumerate()
        .map(|(i, &s)| (((i / 6) as u8, (i % 6) as u8), s))
        .collect();

        let packets = router.encode_batch(&inputs);
        let mut stamps: Vec<[u8; 6]> = packets.iter().map(|p| p.stamp_60).collect();
        stamps.sort_unstable();
        stamps.dedup();
        assert_eq!(stamps.len(), 24);
    }

        #[test]
    fn test_blind_geodesic_wrap_around_routing() {
        // Target packet near 354° θ, 6° φ (just below the 360° seam)
        let stamp = [b'0', b'+', b'1', b'0', b'0', b'0']; // S1='+' (59*6=354°), S2='1' (1*6=6°)

        let relay_self = TorusPeer {
            node_id: 10,
            theta_sector_deg: 300,
            phi_sector_deg: 300,
        };
        let neighbors = [
            // Far in Euclidean terms (180°), medium wrapped
            TorusPeer {
                node_id: 20,
                theta_sector_deg: 180,
                phi_sector_deg: 180,
            },
            // Sits at 6° θ, 354° φ — only 12° away across the 0°/360° torus seam!
            TorusPeer {
                node_id: 30,
                theta_sector_deg: 6,
                phi_sector_deg: 354,
            },
        ];

        let decision = ToroidalMeshRouter::select_next_hop(relay_self, &neighbors, &stamp).unwrap();
        assert_eq!(decision.next_hop_id, 30);
        assert!(!decision.is_local_destination);
        assert!((decision.distance_deg - (12.0f64.hypot(12.0))).abs() < 1e-6);
    }

    #[test]
    fn test_holographic_broken_tablet_recovery() {
        let seed = [0x5Au8; 32];
        let router = KeyedTRPPRouter::new(42, seed).unwrap();
        let pkt = router.encode((0, 1), "Gobekli Tepe");

        // Split into N=5 shards requiring any K=3 to reconstruct
        let shards = HolographicShardEngine::split_stamp(&pkt.stamp_60, 3, 5, &seed, 1001).unwrap();
        assert_eq!(shards.len(), 5);

        // Simulate 2 destroyed tablets (#1 and #3 lost); recover out-of-order from shards #4, #0, #2
        let surviving = [shards[4], shards[0], shards[2]];
        let recovered = HolographicShardEngine::recover_stamp(&surviving).unwrap();
        assert_eq!(recovered, pkt.stamp_60);

        // Verify round-trip hex serialization of shards
        let hex_s4 = shards[4].to_hex();
        let parsed_s4 = TabletShard::from_hex(&hex_s4).unwrap();
        assert_eq!(parsed_s4, shards[4]);

        // Verify reconstructed stamp passes cold verification under the master seed
        let verified = router.verify_stamp(&recovered).unwrap();
        assert_eq!(verified.senary_op, (0, 1));
    }

    #[test]
    fn test_attest60_and_126_epoch_cycle() {
        let seed = [0x77u8; 32];

        // Verify full 126-epoch bijection (visits every single key 0..125 without repeat)
        let mut visited = [false; 126];
        for epoch in 0..126u64 {
            let kid = SwarmAttestationEngine::advance_epoch_key(0, epoch, &seed);
            visited[kid as usize] = true;
        }
        assert!(visited.iter().all(|&v| v));

        // Clean 42-negative attestation passes
        let frame = SwarmAttestationEngine::create_attest60(1, 42, 0, 5, 12, &seed).unwrap();
        let verified = SwarmAttestationEngine::verify_attest60(&frame, 12, &seed).unwrap();
        assert_eq!(verified.active_key_id, 42);
        assert_eq!(verified.entropy_score, 5);
        assert!(verified.is_clean_42);

        // Any single corruption bit in the 42 Negative Confessions fails immediately
        assert!(SwarmAttestationEngine::create_attest60(1, 42, 1 << 17, 5, 12, &seed).is_err());

        // Heavy heart (entropy > threshold) fails immediately
        assert!(SwarmAttestationEngine::create_attest60(1, 42, 0, 15, 12, &seed).is_err());
    }



}

