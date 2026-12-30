pub struct Line {
    pub seconds: u32,
    pub artist: String,
    pub title: String,
    pub rel_path: String,
}

pub fn render(lines: &[Line]) -> String {
    let mut out = String::from("#EXTM3U\n");
    for line in lines {
        let info = if line.artist.is_empty() {
            clean(&line.title)
        } else {
            format!("{} - {}", clean(&line.artist), clean(&line.title))
        };
        out.push_str(&format!("#EXTINF:{},{}\n", line.seconds, info));
        out.push_str(&format!("../{}\n", line.rel_path));
    }
    out
}

fn clean(part: &str) -> String {
    part.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
