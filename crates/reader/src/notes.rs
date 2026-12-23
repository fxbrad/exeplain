use crate::touch::Touch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note {
    pub text: &'static str,
    pub touch: Touch,
    pub weight: Weight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Weight {
    Ordinary,
    Worrying,
    Harmful,
}

struct Rule {
    all: &'static [&'static str],
    any: &'static [&'static str],
    note: Note,
}

const fn calm(text: &'static str, touch: Touch) -> Note {
    Note {
        text,
        touch,
        weight: Weight::Ordinary,
    }
}

const fn worrying(text: &'static str, touch: Touch) -> Note {
    Note {
        text,
        touch,
        weight: Weight::Worrying,
    }
}

const fn harmful(text: &'static str, touch: Touch) -> Note {
    Note {
        text,
        touch,
        weight: Weight::Harmful,
    }
}

const RULES: &[Rule] = &[
    Rule {
        all: &[],
        any: &[
            "\\login data",
            "/login data",
            "logins.json",
            "key4.db",
            "\\web credentials",
            "\\cookies",
            "\\local storage\\",
        ],
        note: harmful(
            "touches a place where saved passwords or sign-ins are kept",
            Touch::Passwords,
        ),
    },
    Rule {
        all: &["curl"],
        any: &[
            " -t ",
            " -f \"",
            " -f '",
            " -d ",
            "--data",
            "--form",
            "--upload-file",
            "=@",
        ],
        note: worrying("sends data from this PC to a website", Touch::Network),
    },
    Rule {
        all: &[],
        any: &[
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
        ],
        note: worrying("sends data from this PC over the internet", Touch::Network),
    },
    Rule {
        all: &[],
        any: &[
            "-outfile",
            "downloadfile(",
            "downloadstring(",
            "start-bitstransfer",
            "bitsadmin",
            "certutil -urlcache",
        ],
        note: calm("downloads something from the internet", Touch::Network),
    },
    Rule {
        all: &[],
        any: &[
            "http://",
            "https://",
            "ftp://",
            "curl ",
            "wget ",
            "invoke-webrequest",
            "invoke-restmethod",
            "net.webclient",
            "net.sockets",
            "xmlhttp",
            "winhttp",
        ],
        note: calm("goes online", Touch::Network),
    },
    Rule {
        all: &[],
        any: &[
            "frombase64string",
            "[char]",
            "chr(",
            "-bxor",
            "fromcharcode",
            "eval(",
            "execute(",
            "exec(",
            "[convert]::",
            "gzipstream",
        ],
        note: worrying(
            "builds hidden commands that can’t be seen in the file",
            Touch::OtherPrograms,
        ),
    },
    Rule {
        all: &[],
        any: &[
            "currentversion\\run",
            "\\programs\\startup",
            "schtasks /create",
            "schtasks.exe /create",
            "register-scheduledtask",
            "new-service",
            "sc create",
        ],
        note: worrying(
            "makes something start by itself with Windows",
            Touch::Startup,
        ),
    },
    Rule {
        all: &["mppreference"],
        any: &["-disable", "-exclusion"],
        note: harmful(
            "weakens the antivirus built into Windows",
            Touch::SecurityTools,
        ),
    },
    Rule {
        all: &["advfirewall"],
        any: &[" off"],
        note: harmful("turns the Windows firewall off", Touch::SecurityTools),
    },
    Rule {
        all: &["windefend"],
        any: &["stop", "delete", "disable"],
        note: harmful(
            "stops the antivirus built into Windows",
            Touch::SecurityTools,
        ),
    },
    Rule {
        all: &["vssadmin", "delete"],
        any: &["shadows"],
        note: harmful(
            "deletes the backups Windows keeps of files",
            Touch::SystemSettings,
        ),
    },
    Rule {
        all: &["powershell"],
        any: &[" -enc", " -e ", " -ec "],
        note: worrying("runs hidden, encoded commands", Touch::OtherPrograms),
    },
    Rule {
        all: &[],
        any: &["invoke-expression", "iex ", "iex(", "| iex", "|iex"],
        note: worrying(
            "runs text as commands, which can hide what it does",
            Touch::OtherPrograms,
        ),
    },
    Rule {
        all: &[],
        any: &[
            "-windowstyle hidden",
            "-w hidden",
            "createnowindow",
            ".run(\"cmd /c",
        ],
        note: worrying("runs something in a hidden window", Touch::OtherPrograms),
    },
    Rule {
        all: &[],
        any: &["set-clipboard", "clipboard.settext", "| clip"],
        note: worrying("changes what you have copied", Touch::Money),
    },
    Rule {
        all: &[],
        any: &["get-clipboard", "clipboard.gettext"],
        note: worrying("reads what you have copied", Touch::Keyboard),
    },
    Rule {
        all: &[],
        any: &["getasynckeystate", "setwindowshookex"],
        note: worrying("can record what is typed", Touch::Keyboard),
    },
    Rule {
        all: &[],
        any: &["copyfromscreen"],
        note: worrying("takes a picture of the screen", Touch::Screen),
    },
    Rule {
        all: &[],
        any: &["\\drivers\\etc"],
        note: worrying(
            "changes which websites this PC’s web addresses lead to",
            Touch::SystemSettings,
        ),
    },
    Rule {
        all: &["net", "user", "/add"],
        any: &[],
        note: worrying("adds a new user account to this PC", Touch::SystemSettings),
    },
    Rule {
        all: &[],
        any: &[
            "localgroup administrators",
            "new-localuser",
            "add-localgroupmember",
        ],
        note: worrying(
            "gives an account full control of this PC",
            Touch::SystemSettings,
        ),
    },
    Rule {
        all: &[],
        any: &[
            "fdenytsconnections",
            "winrm quickconfig",
            "enable-psremoting",
        ],
        note: worrying(
            "lets this PC be controlled from another one",
            Touch::SystemSettings,
        ),
    },
    Rule {
        all: &[],
        any: &[
            "bcdedit",
            "takeown ",
            "icacls ",
            "format c:",
            "cipher /w",
            "diskpart",
        ],
        note: worrying("changes protected parts of Windows", Touch::SystemSettings),
    },
    Rule {
        all: &[],
        any: &["adodb.stream", ".savetofile"],
        note: worrying("can save a hidden download as a file", Touch::Files),
    },
];

const DELETES: &[&str] = &["del ", "erase ", "rd ", "rmdir ", "remove-item", "rm "];

const OWN_FILES: &[&str] = &[
    "documents",
    "pictures",
    "desktop",
    "videos",
    "music",
    "onedrive",
];

const TALK: &[&str] = &[
    "echo ",
    "echo.",
    "title ",
    "rem ",
    "::",
    "#",
    ";",
    "'",
    "//",
    "write-host",
    "write-output",
    "read-host",
    "print(",
    "msgbox",
    "pause",
    "windows registry",
];

pub fn is_talk(line: &str) -> bool {
    let line = line.trim().trim_start_matches('@').to_lowercase();
    TALK.iter().any(|word| line.starts_with(word))
}

pub fn on(line: &str) -> Vec<Note> {
    let line = line.to_lowercase().replace(['^', '`'], "");
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let has = |word: &&str| line.contains(*word);
    let mut out: Vec<Note> = RULES
        .iter()
        .filter(|rule| {
            rule.all.iter().all(has) && (rule.any.is_empty() || rule.any.iter().any(has))
        })
        .map(|rule| rule.note)
        .collect();
    let deletes = line.split(['&', '|', ';', '(', '{']).any(|step| {
        DELETES
            .iter()
            .any(|word| step.trim_start().trim_start_matches('@').starts_with(word))
    });
    if deletes && line.contains(['*', '\\']) && OWN_FILES.iter().any(has) {
        out.push(harmful("permanently deletes your own files", Touch::Files));
    }
    out
}
