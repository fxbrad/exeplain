const BUILTINS: &[&str] = &[
    "cd", "chdir", "cls", "color", "dir", "echo", "endlocal", "exit", "goto", "pause", "popd",
    "prompt", "pushd", "rem", "set", "setlocal", "title", "type", "ver", "vol",
];

pub fn only_harmless(source: &str) -> bool {
    let source = source.replace("\r\n", "\n");
    if source
        .chars()
        .any(|c| (c.is_control() && c != '\n' && c != '\t') || !c.is_ascii())
    {
        return false;
    }
    let mut commands = 0;
    for line in source.lines() {
        let line = line.replace("\"%~dp0\"", "here");
        if line.contains(['%', '!', '^', '>', '<', '(', ')']) {
            return false;
        }
        for command in line.split(['&', '|']) {
            let command = command.trim().trim_start_matches('@').trim_start();
            if command.is_empty() || command.starts_with(':') {
                continue;
            }
            let end = command
                .find(|c: char| !c.is_ascii_alphanumeric())
                .unwrap_or(command.len());
            let (name, rest) = command.split_at(end);
            let separated = rest.is_empty() || rest.starts_with([' ', '\t']) || rest == ".";
            if !separated || !BUILTINS.contains(&name.to_ascii_lowercase().as_str()) {
                return false;
            }
            commands += 1;
        }
    }
    commands > 0
}

#[cfg(test)]
mod tests {
    use super::only_harmless;

    #[test]
    fn accepts_builtins() {
        assert!(only_harmless(
            "@echo off\r\ntitle Hello\r\ncd /d \"%~dp0\"\r\necho Hi there & echo.\r\npause\r\n"
        ));
    }

    #[test]
    fn rejects_everything_else() {
        for source in [
            "",
            "del /q *",
            "echo hi & del *",
            "echo hi\ndel *",
            "timeout 5",
            "%x%",
            "set \"x=a & del *\"\necho %x%",
            "echo x > run.cmd",
            "d^el *",
            "echo hi\rdel *",
            "echo\\..\\tool.exe",
            "echo.exe",
            "setlocal enabledelayedexpansion\n!x!",
            "if exist a del a",
            "start game.exe",
        ] {
            assert!(!only_harmless(source), "{source:?}");
        }
    }
}
