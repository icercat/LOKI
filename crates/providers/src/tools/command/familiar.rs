//! What may run unasked while a yes lasts, once the reviewer agrees: commands
//! that look around, and the usual checks of a project. Looking for bad words
//! will always miss some, so whatever is not on this list is asked about.

/// The first words of a command. Another subcommand needs its own line.
const FAMILIAR: &[&str] = &[
    // Looking around, in sh.
    "ls", "pwd", "cat", "head", "tail", "wc", "nl", "sort", "uniq", "cut", "tr", "grep", "egrep",
    "fgrep", "rg", "find", "tree", "stat", "du", "df", "which", "whereis", "echo", "printf",
    "date", "whoami", "uname", "uptime", "basename", "dirname", "realpath", "readlink", "diff",
    "cmp", "comm", "shasum", "sha256sum", "md5", "md5sum", "true", "sleep",
    // And in PowerShell.
    "dir", "gci", "get-childitem", "gc", "type", "get-content", "gl", "get-location", "gi",
    "get-item", "test-path", "resolve-path", "get-filehash", "select", "select-object", "sls",
    "select-string", "sort-object", "where-object", "foreach-object", "measure",
    "measure-object", "group", "group-object", "compare-object", "get-unique", "format-table",
    "ft", "format-list", "fl", "out-string", "convertto-json", "convertfrom-json", "write-output",
    "write-host", "get-date", "get-process", "gps", "get-service", "get-psdrive", "get-command",
    "gcm", "get-help", "where.exe", "findstr", "tasklist", "hostname", "ver", "nvidia-smi",
    // Projects.
    "git status", "git diff", "git log", "git show", "git add", "git commit", "git blame",
    "git ls-files", "git rev-parse", "git describe", "git shortlog", "git --version",
    "cargo build", "cargo check", "cargo test", "cargo clippy", "cargo doc", "cargo tree",
    "cargo fmt", "cargo --version", "rustc --version",
    "npm test", "npm run build", "npm run test", "npm run lint", "npm run check",
    "npm run typecheck", "npm ls", "npm --version",
    "pnpm test", "pnpm build", "pnpm lint", "pnpm run build", "pnpm run test", "pnpm run lint",
    "pnpm run check", "pnpm run typecheck", "pnpm ls", "pnpm --version",
    "yarn test", "yarn build", "yarn lint", "yarn --version", "bun test", "bun --version",
    "go build", "go test", "go vet", "go version", "dotnet build", "dotnet test",
    "dotnet --version", "node --version", "node -v", "python --version", "python3 --version",
];

/// Some of these write a file when given the right argument.
fn only_reads(words: &[&str]) -> bool {
    let (name, rest) = (words[0], &words[1..]);
    match name {
        // Both take shortened long options, such as `--out` and `--compress-p`.
        "sort" | "tree" => !rest
            .iter()
            .any(|word| word.starts_with("--") || word.starts_with('-') && word.contains('o')),
        // `uniq in out` writes to `out`.
        "uniq" => rest.iter().all(|word| word.starts_with('-')),
        "date" | "hostname" => rest.iter().all(|word| word.starts_with(['-', '+'])),
        "nvidia-smi" => rest
            .iter()
            .all(|word| ["-q", "-l"].contains(word) || word.starts_with("--query-")),
        _ => true,
    }
}

/// `$_.Length -gt 5` looks at something, `$_.IsReadOnly = $false` does not.
/// The others are what follows `(...)`.
fn is_look(part: &str) -> bool {
    part.starts_with("$_") && !part.contains('=') || [".count", ".length"].contains(&part)
}

/// Whether every step of `command`, in lower case and without quotes, is on
/// the list. Quoted text is taken apart too, which only asks more often.
pub(super) fn is_familiar(command: &str) -> bool {
    command
        .split([';', '&', '|', '\n', '(', ')', '{', '}'])
        .map(str::trim)
        // What is left of `2>&1`.
        .filter(|part| !part.is_empty() && !part.chars().all(|char| char.is_ascii_digit()))
        .all(|part| {
            let words: Vec<&str> = part.split_whitespace().collect();
            is_look(part)
                || only_reads(&words)
                    && FAMILIAR.iter().any(|known| {
                        let known = known.split(' ');
                        let length = known.clone().count();
                        words.len() >= length && known.eq(words[..length].iter().copied())
                    })
        })
}
