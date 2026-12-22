use exeplain_common::Evidence;

const PASSWORD_STORES: &[&str] = &[
    "\\login data",
    "/login data",
    "logins.json",
    "key4.db",
    "\\web credentials",
];

const SENDERS: &[&str] = &[
    "discord.com/api/webhooks",
    "discordapp.com/api/webhooks",
    "api.telegram.org/bot",
    "-method post",
    "-method \"post\"",
    "-method 'post'",
    "-infile",
    "uploadfile(",
    "uploaddata(",
    "uploadstring(",
    "curl -t ",
    "curl -f ",
    "--upload-file",
    "--data-binary",
];

const NETWORK: &[&str] = &[
    "http://",
    "https://",
    "ftp://",
    "invoke-webrequest",
    "invoke-restmethod",
    "net.webclient",
    "net.sockets",
    "start-bitstransfer",
    "bitsadmin",
    "msxml2.xmlhttp",
    "winhttp.winhttprequest",
];

const STARTUP: &[&str] = &[
    "currentversion\\run",
    "start menu\\programs\\startup",
    "schtasks /create",
    "schtasks.exe /create",
    "register-scheduledtask",
];

#[derive(Debug, Default)]
pub struct Matches {
    pub passwords: Option<Evidence>,
    pub sends: Option<Evidence>,
    pub network: Option<Evidence>,
    pub startup: Option<Evidence>,
}

pub fn scan_script(source: &str) -> Matches {
    let mut matches = Matches::default();
    for (index, line) in source.lines().enumerate() {
        let lower = line.trim().to_lowercase();
        let comment = ["#", "::", "rem ", "'", "//"];
        if comment.iter().any(|mark| lower.starts_with(mark)) {
            continue;
        }
        let place = || format!("line {}", index + 1);
        note(
            &mut matches.passwords,
            PASSWORD_STORES,
            &lower,
            line,
            "Reads saved passwords",
            place,
        );
        note(
            &mut matches.sends,
            SENDERS,
            &lower,
            line,
            "Sends data away",
            place,
        );
        note(
            &mut matches.network,
            NETWORK,
            &lower,
            line,
            "Goes online",
            place,
        );
        note(
            &mut matches.startup,
            STARTUP,
            &lower,
            line,
            "Starts with Windows",
            place,
        );
    }
    matches
}

pub fn scan_text(text: &str) -> Matches {
    let lower = text.to_lowercase();
    let mut matches = Matches::default();
    let place = || "text inside the program".to_string();
    note(
        &mut matches.passwords,
        PASSWORD_STORES,
        &lower,
        "",
        "Reads saved passwords",
        place,
    );
    note(
        &mut matches.startup,
        STARTUP,
        &lower,
        "",
        "Starts with Windows",
        place,
    );
    matches
}

fn note(
    slot: &mut Option<Evidence>,
    needles: &[&str],
    lower: &str,
    line: &str,
    claim: &str,
    place: impl Fn() -> String,
) {
    if slot.is_some() {
        return;
    }
    if let Some(needle) = needles.iter().find(|needle| lower.contains(**needle)) {
        let shown = if line.is_empty() { needle } else { line.trim() };
        *slot = Some(Evidence {
            claim: claim.into(),
            location: place(),
            excerpt: shown.chars().take(160).collect(),
        });
    }
}
