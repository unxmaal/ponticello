pub fn silent(frames: usize, seed: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(frames * 417);
    for _ in 0..frames {
        out.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
        out.resize(out.len() + 412, 0);
        out.push(seed);
    }
    out
}
