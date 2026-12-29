//! Offline release check using the same key and verification code as the updater.
//! `cargo run -p loki-helpers --example verify_update -- <setup> [zip] <manifest>`

use std::{
    env,
    ffi::OsStr,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::ExitCode,
};

use loki_helpers::update::{Channel, Package, verify_bytes, verify_manifest};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn read_file(path: &Path, name: &str, limit: u64) -> Result<Vec<u8>, String> {
    if path.file_name() != Some(OsStr::new(name)) {
        return Err(format!("Expected file name {name}"));
    }
    let problem = |e: std::io::Error| format!("{name}: {e}");
    let meta = fs::symlink_metadata(path).map_err(problem)?;
    if !meta.is_file() || !(1..=limit).contains(&meta.len()) {
        return Err(format!("Invalid file or size: {name}"));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(problem)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(problem)?;
    if bytes.len() as u64 != meta.len() {
        return Err(format!("File size changed while reading {name}"));
    }
    Ok(bytes)
}

fn verify() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [setup, zip @ .., manifest] = args.as_slice() else {
        return Err("Usage: verify_update <setup> [zip] <manifest>".into());
    };
    if zip.len() > 1 {
        return Err("Expected at most one server ZIP".into());
    }
    let envelope = read_file(manifest, "loki-update.json", 32 * 1024)?;
    let packages = std::iter::once((Package::Desktop, setup))
        .chain(zip.iter().map(|path| (Package::Server, path)));
    for (package, path) in packages {
        let release = verify_manifest(&envelope, VERSION, Channel::Stable, package)?;
        let bytes = read_file(path, &release.name, release.size)?;
        verify_bytes(&release, &bytes).map_err(|e| format!("{}: {e}", release.name))?;
        println!("{}  {}", release.sha256, release.name);
    }
    Ok(())
}

fn main() -> ExitCode {
    match verify() {
        Ok(()) => {
            println!("Verified Loki {VERSION} stable");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("verify_update: {error}");
            ExitCode::FAILURE
        }
    }
}
