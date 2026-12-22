use goblin::pe::PE;

const NETWORK_LIBRARIES: &[&str] = &["ws2_32.dll", "wininet.dll", "winhttp.dll", "urlmon.dll"];

pub struct Program {
    pub network: Option<String>,
    pub text: String,
}

pub fn inspect(bytes: &[u8]) -> Option<Program> {
    let pe = PE::parse(bytes).ok()?;
    let network = pe
        .libraries
        .iter()
        .find(|name| NETWORK_LIBRARIES.contains(&name.to_ascii_lowercase().as_str()))
        .map(|name| name.to_string());
    Some(Program {
        network,
        text: text_in(bytes),
    })
}

fn text_in(bytes: &[u8]) -> String {
    let mut text = String::new();
    collect(bytes.iter().map(|byte| u16::from(*byte)), &mut text);
    for offset in 0..2 {
        let units = bytes.get(offset..).unwrap_or_default().chunks_exact(2);
        collect(
            units.map(|pair| u16::from_le_bytes([pair[0], pair[1]])),
            &mut text,
        );
    }
    text
}

fn collect(units: impl Iterator<Item = u16>, text: &mut String) {
    let mut start = text.len();
    for unit in units {
        if (0x20..0x7f).contains(&unit) {
            text.push(unit as u8 as char);
        } else {
            if text.len() - start < 6 {
                text.truncate(start);
            } else {
                text.push('\n');
            }
            start = text.len();
        }
    }
    if text.len() - start < 6 {
        text.truncate(start);
    } else {
        text.push('\n');
    }
}
