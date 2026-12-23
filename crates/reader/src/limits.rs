#[derive(Debug, Clone)]
pub struct Limits {
    pub file_bytes: usize,
    pub part_bytes: usize,
    pub total_bytes: usize,
    pub parts: usize,
    pub depth: usize,
    pub turns: usize,
    pub spend_usd: f64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            file_bytes: 256 << 20,
            part_bytes: 128 << 20,
            total_bytes: 512 << 20,
            parts: 400,
            depth: 5,
            turns: 60,
            spend_usd: 2.0,
        }
    }
}
