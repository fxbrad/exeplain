pub struct Known {
    pub sha256: &'static str,
    pub summary: &'static str,
}

const DANGEROUS: &[Known] = &[Known {
    sha256: "275a021bbfb6489e54d471899f7db9d1663fc695ec2fe2a2c4538aabf651fd0f",
    summary: "This is the standard file for testing antivirus apps. It can’t hurt your PC.",
}];

pub fn dangerous(sha256: &str) -> Option<&'static Known> {
    DANGEROUS.iter().find(|known| known.sha256 == sha256)
}
