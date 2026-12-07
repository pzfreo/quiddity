//! Shared by the kernel tests: the fixtures (kept with the workspace's), the shared STEP corpus,
//! and the lists of known differences.

#![allow(dead_code)]

#[cfg(feature = "presentation")]
pub mod ink;
#[path = "../../../../tests/common/parallel.rs"]
pub mod parallel;
pub mod pmi_conformance;
pub mod pmi_datums;
pub mod pmi_gaps;
#[cfg(all(feature = "json-import", feature = "presentation"))]
pub mod pmi_source;
pub mod pmi_targets;
pub mod pmi_usage;
#[path = "../../../../tests/common/snapshot.rs"]
pub mod snapshot;
pub mod step_equivalent;

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The workspace's fixtures directory.
pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

pub fn load(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(fixtures().join(name)).unwrap()).unwrap()
}

/// Select just the spatial edges used to establish an independent integration reference.
pub fn with_spatial_edges(
    path: &Path,
    edges: &std::collections::BTreeSet<u64>,
) -> haecceity::brep::Part {
    let bytes =
        haecceity::step::decode_step_file_bytes(path, std::fs::read(path).unwrap()).unwrap();
    let mut changed = std::collections::BTreeSet::new();
    let original = std::str::from_utf8(&bytes).unwrap();
    let mut modified = String::with_capacity(original.len());
    for record in original.split_inclusive(';') {
        let id = record
            .trim_start()
            .split_once('=')
            .and_then(|(lhs, _)| lhs.trim_end().strip_prefix('#')?.parse::<u64>().ok());
        if let Some(id) = id.filter(|id| edges.contains(id)) {
            let flag = if record.contains(".PCURVE_S1.") {
                ".PCURVE_S1."
            } else {
                ".PCURVE_S2."
            };
            assert_eq!(record.matches(flag).count(), 1);
            assert!(changed.insert(id));
            modified.push_str(&record.replace(flag, ".CURVE_3D."));
        } else {
            modified.push_str(record);
        }
    }
    assert_eq!(&changed, edges);
    haecceity::read_step(modified.as_bytes()).unwrap()
}

/// The shared corpus: `QUIDDITY_CORPUS`, when it names a directory.
pub fn corpus_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("QUIDDITY_CORPUS")?);
    dir.is_dir().then_some(dir)
}

/// The corpus manifest's parts (`tests/fixtures/corpus.json`), each with its position in the
/// manifest, its name and its path under the corpus.
pub fn corpus_parts(dir: &Path) -> Vec<(usize, (String, PathBuf))> {
    load("corpus.json")["files"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let file = e["file"].as_str().unwrap().to_string();
            let path = dir.join(&file);
            (i, (file, path))
        })
        .collect()
}

/// The 100 files of the corpus at quiddity-corpus 3ef0659, in that manifest's order
/// (`tests/fixtures/corpus_first100.txt`). Checks measured over that corpus (sample seeds,
/// shares, counts) keep to these files, so adding files to the corpus cannot move them.
pub fn first_corpus() -> Vec<String> {
    std::fs::read_to_string(fixtures().join("corpus_first100.txt"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Every listed difference must carry a verdict and a reason.
pub fn check_verdicts(list: &str, entries: &[Value]) {
    const VERDICTS: [&str; 5] = [
        "rust-correct",
        "rust-wrong",
        "equivalent",
        "undetermined",
        "not-applicable",
    ];
    for e in entries {
        assert!(
            e["verdict"].as_str().is_some_and(|v| VERDICTS.contains(&v)),
            "{list}: entry without a verdict ({VERDICTS:?}): {e}"
        );
        assert!(
            e["reason"].is_string(),
            "{list}: entry without a reason: {e}"
        );
    }
}

/// SHA-256 (FIPS 180-4) of `data`, lower-case hex (captures and pins record their file's).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for (a, b) in h.iter_mut().zip(v) {
            *a = a.wrapping_add(b);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// Deterministic sample points: `n` points spread over *bounds* grown by 5% each side, from a
/// fixed xorshift sequence seeded by *seed*, so every run and platform reads the same points.
pub fn sample_points(bounds: &haecceity::geom::Bounds, n: usize, seed: u64) -> Vec<[f64; 3]> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    (0..n)
        .map(|_| {
            [0, 1, 2].map(|i| {
                let (lo, hi) = (bounds.min[i], bounds.max[i]);
                let pad = 0.05 * (hi - lo);
                lo - pad + next() * (hi - lo + 2.0 * pad)
            })
        })
        .collect()
}
