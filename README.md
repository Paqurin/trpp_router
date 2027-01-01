
# `trpp_router` — Topologically Routed Pointer Protocol (RFC-0027)

Zero-dependency Rust implementation of **RFC-0027**, a post-literate semantic pointer protocol combining:
- **Mycenaean Linear B `CV` Syllabary Reduction:** Normalizes semantic anchors onto a periodic 13-consonant × 5-vowel **2-Torus ($T^2$)** with automatic **4D $D_4$ polytope lift detection** for consonant clusters and degenerate dead zones.
- **256-Bit Master Seed + 126-Key $\binom{9}{4}$ Sub-Lattice Keyring:** Compartmentalizes routing tables behind a 256-bit pre-shared seed and 126 selectable 4-row sub-lattices.
- **22/27 *Sofit* Terminal Parity & Protected Namespace Routing:** Dual-weight boundary MAC with deterministic step-around protection for reserved root addresses (`mod 26`).
- **6-Byte Sexagesimal Physical Stamps (`STAMP60`):** Fixed-width Base-60 serializer engineered for air-gapped cold storage, physical engraving, and low-bandwidth agent channels.

## Quickstart
```
bash
# Run unit test suite (including 256-bit seed isolation & 24-scroll collision check)
cargo test --release

# Mint an air-gapped 256-bit master seed from CSPRNG + Sound Card + Mouse jitter
cargo run --release --bin trpp_keygen
```

## Licensing & Commercial Use
This repository (`trpp_router` and `RFC-0027`) is licensed under the **Functional Source License, Version 1.1 (FSL-1.1-MIT)** with an explicit restriction against unauthorized commercial AI training/ingestion.

- **Individuals, Researchers & Internal Non-Competing Use:** Free to read, audit, build, and run locally.
- **Commercial Products, Hosted APIs, Enterprise Deployments & AI Platforms:** Requires a separate commercial license. Open a GitHub Issue titled `Commercial Licensing Inquiry` or message the repository owner Paqurin via GitHub for commercial licensing terms.

- **Future Conversion:** This specific v0.3.0 snapshot converts to the permissive MIT License on **January 1, 2029**.## Protocol Specifications
- 
- **[RFC-0027](RFC-0027.md) (`v0.3.0` — Implemented):** Core toroidal phoneme router, 256-bit seed + 126-key C(9, 4) keyring, and `STAMP60` cold-storage serializer.
- **[RFC-0028](RFC-0028.md) (`v0.4.0-draft` — Proposed):** Multi-hop blind geodesic forwarding on T², K-of-N holographic shard reconstruction, and `ATTEST60` negative handshakes.

