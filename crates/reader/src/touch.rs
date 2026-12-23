use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Touch {
    Network,
    Passwords,
    Startup,
    Files,
    Keyboard,
    Screen,
    OtherPrograms,
    SecurityTools,
    SystemSettings,
    Money,
    Nothing,
}

const IMPORTS: &[(Touch, &[&str])] = &[
    (
        Touch::Network,
        &[
            "internetopen",
            "internetconnect",
            "internetreadfile",
            "httpopenrequest",
            "httpsendrequest",
            "winhttpopen",
            "winhttpconnect",
            "winhttpsendrequest",
            "urldownloadtofile",
            "urlopenstream",
            "wsastartup",
            "wsasocket",
            "wsaconnect",
            "getaddrinfo",
            "gethostbyname",
            "ftpputfile",
            "dnsquery",
        ],
    ),
    (
        Touch::Passwords,
        &[
            "cryptunprotectdata",
            "credenumerate",
            "credread",
            "vaultenumerate",
            "vaultgetitem",
            "lsaretrieveprivatedata",
            "samconnect",
            "minidumpwritedump",
        ],
    ),
    (
        Touch::Startup,
        &["createservice", "changeserviceconfig", "netschedulejobadd"],
    ),
    (
        Touch::Keyboard,
        &[
            "setwindowshookex",
            "getasynckeystate",
            "getkeyboardstate",
            "getrawinputdata",
            "registerrawinputdevices",
            "getclipboarddata",
        ],
    ),
    (
        Touch::Screen,
        &["bitblt", "printwindow", "capcreatecapturewindow"],
    ),
    (
        Touch::OtherPrograms,
        &[
            "createprocess",
            "shellexecute",
            "winexec",
            "writeprocessmemory",
            "createremotethread",
            "ntcreatethreadex",
            "queueuserapc",
            "virtualallocex",
            "setthreadcontext",
            "ntunmapviewofsection",
            "openprocess",
            "ntwritevirtualmemory",
            "system",
            "_wsystem",
            "terminateprocess",
        ],
    ),
    (
        Touch::SecurityTools,
        &["adjusttokenprivileges", "ntloaddriver", "blockinput"],
    ),
    (
        Touch::SystemSettings,
        &[
            "regsetvalue",
            "regcreatekey",
            "regdeletekey",
            "regdeletevalue",
            "shsetvalue",
        ],
    ),
    (
        Touch::Files,
        &[
            "createfile",
            "writefile",
            "deletefile",
            "movefile",
            "copyfile",
            "findfirstfile",
            "cryptencrypt",
            "bcryptencrypt",
        ],
    ),
];

pub fn of_import(name: &str) -> Option<Touch> {
    let lower = name.to_ascii_lowercase();
    IMPORTS.iter().find_map(|(touch, names)| {
        names
            .iter()
            .any(|known| {
                lower.strip_prefix(known).is_some_and(|rest| {
                    matches!(
                        rest,
                        "" | "a" | "w" | "ex" | "exa" | "exw" | "2" | "2a" | "2w"
                    ) || matches!(rest, "asusera" | "asuserw" | "withtokenw" | "withlogonw")
                        || matches!(rest, "_a" | "_w" | "transacteda" | "transactedw")
                })
            })
            .then_some(*touch)
    })
}

pub fn must_be_examined(touch: Touch) -> bool {
    !matches!(touch, Touch::Files | Touch::Nothing)
}
