//! 只在執行指令的電腦下載獨立 Server，不連線到執行中的主機。

use std::{
    fs,
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
};

use loki_helpers::update::{self, Channel, Package};
use tempfile::NamedTempFile;

use crate::Outcome;

#[derive(clap::Args)]
pub struct UpdateOptions {
    /// stable 只接收正式版，preview 也接收預覽版。
    #[arg(long, value_name = "stable|preview", value_parser = parse_channel, default_value = "stable")]
    channel: Channel,
    /// 儲存 ZIP 的本機資料夾，預設為目前工作目錄。已有同名檔案時不會覆寫。
    #[arg(long, value_name = "PATH", default_value = ".")]
    download_dir: PathBuf,
}

fn parse_channel(value: &str) -> Result<Channel, &'static str> {
    match value {
        "stable" => Ok(Channel::Stable),
        "preview" => Ok(Channel::Preview),
        _ => Err("更新通道必須是 stable 或 preview"),
    }
}

pub async fn run(options: UpdateOptions) -> Outcome {
    let Some(release) = update::check(options.channel, Package::Server).await? else {
        println!("目前選擇的通道沒有較新的 0.3.x 獨立 Server 版本。");
        return Ok(());
    };

    // 共用模組會驗證清單簽章與 Server 檔名，下載時再核對大小及 SHA-256。
    let path = options.download_dir.join(&release.name);
    let conflict = || {
        format!(
            "{} 已存在，請用 --download-dir 指定其他資料夾。",
            path.display()
        )
    };
    if path
        .try_exists()
        .map_err(|e| format!("無法檢查下載位置：{e}"))?
    {
        return Err(conflict().into());
    }
    println!("正在下載 Windows x64 獨立 Server {}…", release.version);
    let bytes = update::download(&release).await?;
    save_zip(&path, &bytes).map_err(|error| match error.kind() {
        ErrorKind::AlreadyExists => conflict(),
        _ => format!("無法儲存更新檔 {}：{error}", path.display()),
    })?;
    println!("已驗證並儲存 {}。請手動安裝，服務未變更。", path.display());
    Ok(())
}

fn save_zip(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().ok_or(ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let mut temp = NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    // 即使下載期間出現同名檔案，也不能覆寫。
    temp.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::{Cli, Command};

    fn options(args: &[&str]) -> UpdateOptions {
        let cli = Cli::try_parse_from(
            ["loki-server", "update"]
                .into_iter()
                .chain(args.iter().copied()),
        )
        .unwrap();
        let Some(Command::Update(options)) = cli.command else {
            panic!("預期為 update 指令");
        };
        options
    }

    #[test]
    fn defaults_to_stable_in_the_working_directory() {
        let parsed = options(&[]);
        assert_eq!(parsed.channel, Channel::Stable);
        assert_eq!(parsed.download_dir, Path::new("."));
    }

    #[test]
    fn accepts_both_channels_and_a_local_directory() {
        assert_eq!(options(&["--channel", "stable"]).channel, Channel::Stable);
        let parsed = options(&["--channel", "preview", "--download-dir", "更新 套件"]);
        assert_eq!(parsed.channel, Channel::Preview);
        assert_eq!(parsed.download_dir, Path::new("更新 套件"));
    }

    #[test]
    fn rejects_unknown_channels_and_url_overrides() {
        for [flag, value] in [["--channel", "beta"], ["--url", "https://example.invalid/"]] {
            assert!(Cli::try_parse_from(["loki-server", "update", flag, value]).is_err());
        }
    }

    #[test]
    fn help_identifies_the_download_as_a_windows_x64_zip() {
        let Err(error) = Cli::try_parse_from(["loki-server", "update", "--help"]) else {
            panic!("預期顯示 update 說明");
        };
        assert_eq!(error.kind(), clap::error::ErrorKind::DisplayHelp);
        assert!(error.to_string().contains("Windows x64 ZIP"));
    }

    #[test]
    fn saving_never_replaces_an_existing_zip_or_leaves_a_partial_file() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("更新");
        let path = dir.join("Loki-Server_0.3.19_x64.zip");
        save_zip(&path, b"first").unwrap();
        let error = save_zip(&path, b"second").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), b"first");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }
}
