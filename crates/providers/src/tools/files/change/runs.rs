//! Which files later run by themselves, or with one click. A yes for a while
//! does not cover them: nobody would look at what they do before they do it.

use std::path::Path;

/// Scripts, programs, and what leads to one, on any system.
const ENDINGS: &[&str] = &[
    // Windows
    "ps1",
    "psm1",
    "psd1",
    "ps1xml",
    "psc1",
    "cdxml",
    "bat",
    "cmd",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "wsc",
    "sct",
    "hta",
    "reg",
    "inf",
    "lnk",
    "url",
    "website",
    "scf",
    "pif",
    "com",
    "exe",
    "scr",
    "msi",
    "msc",
    "cpl",
    "dll",
    "chm",
    "application",
    "gadget",
    "library-ms",
    "search-ms",
    "settingcontent-ms",
    "appref-ms",
    "rdp",
    "ahk",
    "au3",
    // Elsewhere
    "sh",
    "bash",
    "zsh",
    "fish",
    "ksh",
    "csh",
    "command",
    "tool",
    "desktop",
    "service",
    "timer",
    "plist",
    "scpt",
    "applescript",
    "terminal",
    "webloc",
    // Languages that need no building
    "py",
    "pyw",
    "pth",
    "rb",
    "pl",
    "php",
    "lua",
    "tcl",
    "mjs",
    "cjs",
    // Steps of building something
    "mk",
    "mak",
    "cmake",
    "gradle",
    "kts",
    "csproj",
    "vbproj",
    "fsproj",
    "vcxproj",
    "props",
    "targets",
    "proj",
    "sln",
    "gemspec",
    "gyp",
    "rake",
    "nsi",
];

/// Run by the programs they belong to, whatever is around them.
const NAMES: &[&str] = &[
    "package.json",
    "deno.json",
    "deno.jsonc",
    "composer.json",
    "build.rs",
    "cargo.toml",
    "makefile",
    "gnumakefile",
    "bsdmakefile",
    "justfile",
    "taskfile.yml",
    "taskfile.yaml",
    "cmakelists.txt",
    "meson.build",
    "build",
    "build.bazel",
    "workspace",
    "configure",
    "rakefile",
    "gemfile",
    "podfile",
    "fastfile",
    "guardfile",
    "vagrantfile",
    "dockerfile",
    "containerfile",
    "docker-compose.yml",
    "docker-compose.yaml",
    "compose.yml",
    "compose.yaml",
    "jenkinsfile",
    "procfile",
    "pyproject.toml",
    "setup.cfg",
    "tox.ini",
    "pom.xml",
    "build.xml",
    "lefthook.yml",
    "crontab",
    "autoexec",
    "desktop.ini",
    "authorized_keys",
    "tasks.json",
];

/// Shell profiles, which only count as hidden while a dot is in front.
const PROFILES: &[&str] = &[
    "profile",
    "bashrc",
    "bash_profile",
    "bash_login",
    "bash_logout",
    "zshrc",
    "zshenv",
    "zprofile",
    "zlogin",
    "kshrc",
    "cshrc",
    "envrc",
];

/// Everything in these starts with the computer or at a set time.
const FOLDERS: &[&str] = &[
    "startup",
    "autostart",
    "launchagents",
    "launchdaemons",
    "startupitems",
    "init.d",
    "cron.d",
    "cron.daily",
    "systemd",
];

fn is_one(list: &[&str], name: &str) -> bool {
    list.contains(&name)
}

/// `before` and `after` are its content, `before` empty for a new file.
pub(super) fn by_itself(path: &Path, before: &str, after: &str) -> bool {
    let path = path.to_string_lossy().to_lowercase();
    let mut parts = path.rsplit(['/', '\\']);
    let name = parts.next().unwrap_or_default();
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    is_one(ENDINGS, ending)
        || is_one(NAMES, name)
        || is_one(PROFILES, name)
        // Such as `vite.config.ts` and `Dockerfile.dev`.
        || name.contains(".config.")
        || name.starts_with("dockerfile.")
        || parts.any(|folder| is_one(FOLDERS, folder))
        || [before, after].iter().any(|text| text.starts_with("#!"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_runs_whatever_it_is_called() {
        for path in [
            "C:\\code\\Build.PS1",
            "C:\\a\\Start Menu\\Programs\\Startup\\notes.txt",
            "/code/package.json",
            "/code/Makefile",
            "/code/crates/a/build.rs",
            "/code/vite.config.ts",
            "/home/me/bashrc",
            "/Users/me/Library/LaunchAgents/a.txt",
            "/a/link.url",
            "/a/tool.py",
        ] {
            assert!(by_itself(Path::new(path), "", "x"), "{path}");
        }
        for path in [
            "/notes/startup.md",
            "/notes/todo.txt",
            "/code/src/main.rs",
            "/code/src/hooks/useApply.ts",
            "/data/table.csv",
            "/site/index.html",
            "/notes/ps1",
        ] {
            assert!(!by_itself(Path::new(path), "", "x"), "{path}");
        }
        let plain = Path::new("/code/tool");
        assert!(by_itself(plain, "", "#!/bin/sh\n") && by_itself(plain, "#!/bin/sh\n", "x"));
    }
}
