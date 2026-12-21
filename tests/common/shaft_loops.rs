//! Start the same truck shaft wires on different edges (#828).
use haecceity::{Part, read_step, step::decode_step_file_bytes};
use std::path::Path;

pub fn reads(path: &Path) -> [Part; 3] {
    let bytes = decode_step_file_bytes(path, std::fs::read(path).unwrap()).unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    let original = read_step(&bytes).unwrap();
    let rotate = |half: bool| {
        // These exports write one EDGE_LOOP per face, each on a single line.
        let mut rotated = String::new();
        let mut count = 0;
        for line in text.split_inclusive('\n') {
            let Some((prefix, list)) = line.split_once("EDGE_LOOP('', (") else {
                rotated.push_str(line);
                continue;
            };
            let (refs, suffix) = list.split_once("))").unwrap();
            let mut edges: Vec<_> = refs.split(", ").collect();
            assert!(edges.len() >= 3);
            let shift = if half { edges.len() / 2 } else { 1 };
            edges.rotate_left(shift);
            rotated.push_str(&format!(
                "{prefix}EDGE_LOOP('', ({})){suffix}",
                edges.join(", ")
            ));
            count += 1;
        }
        assert_eq!(count, original.faces.len());
        read_step(rotated.as_bytes()).unwrap()
    };
    let one = rotate(false);
    let half = rotate(true);
    [original, one, half]
}

pub fn senses(part: &Part) -> Vec<bool> {
    part.faces.iter().map(|f| f.reversed).collect()
}
