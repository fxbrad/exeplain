pub const LINE_WIDTH: usize = 1000;
const MIN_STRING: usize = 5;
const MAX_STRINGS: usize = 400_000;

#[derive(Debug, Clone)]
pub struct Located {
    pub offset: usize,
    pub text: String,
}

pub fn decode(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return Some(String::from_utf8_lossy(rest).into_owned());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return Some(utf16(rest, u16::from_le_bytes));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return Some(utf16(rest, u16::from_be_bytes));
    }
    if bytes.is_empty() {
        return Some(String::new());
    }
    let sample = &bytes[..bytes.len().min(8192)];
    let odd_zeros = sample
        .iter()
        .skip(1)
        .step_by(2)
        .filter(|b| **b == 0)
        .count();
    if sample.len() >= 8 && odd_zeros * 10 >= sample.len() * 4 {
        let text = utf16(bytes, u16::from_le_bytes);
        return looks_like_text(&text).then_some(text);
    }
    if bytes.contains(&0) {
        return None;
    }
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|b| *b as char).collect(),
    };
    looks_like_text(&text).then_some(text)
}

fn utf16(bytes: &[u8], join: fn([u8; 2]) -> u16) -> String {
    let units = bytes.as_chunks::<2>().0.iter().map(|pair| join(*pair));
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

fn looks_like_text(text: &str) -> bool {
    let mut total = 0usize;
    let mut odd = 0usize;
    for c in text.chars().take(16384) {
        total += 1;
        let control = c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{c}');
        if control || c == char::REPLACEMENT_CHARACTER {
            odd += 1;
        }
    }
    odd * 50 <= total
}

pub fn lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.len() <= LINE_WIDTH {
            out.push(line.to_owned());
            continue;
        }
        let mut current = String::with_capacity(LINE_WIDTH);
        for c in line.chars() {
            if current.len() + c.len_utf8() > LINE_WIDTH {
                out.push(std::mem::take(&mut current));
            }
            current.push(c);
        }
        out.push(current);
    }
    out
}

pub fn strings(bytes: &[u8]) -> (Vec<Located>, bool) {
    let mut out = Vec::new();
    let printable = |b: u8| (0x20..0x7f).contains(&b) || b == b'\t';
    let mut i = 0;
    while i < bytes.len() && out.len() < MAX_STRINGS {
        if !printable(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        let wide = bytes.get(i + 1) == Some(&0);
        let step = if wide { 2 } else { 1 };
        let mut text = String::new();
        while i < bytes.len()
            && printable(bytes[i])
            && (!wide || bytes.get(i + 1) == Some(&0))
            && text.len() < LINE_WIDTH
        {
            text.push(bytes[i] as char);
            i += step;
        }
        if text.len() >= MIN_STRING {
            out.push(Located {
                offset: start,
                text,
            });
        } else if wide {
            i = start + 1;
        }
    }
    let complete = out.len() < MAX_STRINGS;
    (out, complete)
}

pub fn squash(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub fn clip(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

pub fn plain(text: &str, limit: usize) -> String {
    let words = text.split_whitespace().filter_map(|word| {
        let lower = word.to_lowercase();
        if lower.contains("://") || lower.starts_with("www.") || lower.contains("](") {
            return Some("(address removed)".to_owned());
        }
        let kept: String = word
            .chars()
            .filter(|c| !c.is_control() && !hidden(*c) && !matches!(c, '<' | '>'))
            .collect();
        (!kept.is_empty()).then_some(kept)
    });
    let text = words.collect::<Vec<_>>().join(" ");
    if text.chars().count() <= limit {
        return text;
    }
    let mut cut: String = text.chars().take(limit.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

fn hidden(c: char) -> bool {
    matches!(c,
        '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}
