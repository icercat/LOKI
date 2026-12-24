//! Folders, other devices, and starting with Windows.

use std::{
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
};

use loki_server::{HostConfig, change_table, set_setting};
use toml::Table;

use super::prompts::{Answer, Leave, Prompts, failed};
use crate::{device, serve::RunOptions};

pub fn files(ui: &mut dyn Prompts, data_dir: &Path) -> Answer<()> {
    loop {
        let tools = HostConfig::look(data_dir).map_err(failed)?.tools;
        let switch = match tools.write {
            true => "改為只能讀取",
            false => "允許修改檔案，每次修改前會先問你",
        };
        let known = tools
            .folders
            .iter()
            .map(|folder| format!("移除 {}", folder.display()));
        let lines: Vec<String> = ["加入資料夾".to_owned(), switch.to_owned()]
            .into_iter()
            .chain(known)
            .chain(["返回".to_owned()])
            .collect();
        let place = ui.choose("Loki 能讀取的資料夾", &lines, 0)?;
        let mut next = tools.clone();
        match place {
            0 => match add_folder(ui, data_dir, &tools.folders) {
                Ok(folder) => next.folders.push(folder),
                Err(Leave::Back) => continue,
                Err(Leave::Failed(problem)) => {
                    ui.say(&problem);
                    continue;
                }
                Err(Leave::Quit) => return Err(Leave::Quit),
            },
            1 => next.write = !next.write,
            place if place == lines.len() - 1 => return Ok(()),
            place => drop(next.folders.remove(place - 2)),
        }
        let table = Table::try_from(next).map_err(failed)?;
        change_table(data_dir, "tools", &table, None)
            .map_err(|error| Leave::Failed(format!("設定不正確：{error}")))?;
    }
}

fn add_folder(ui: &mut dyn Prompts, data_dir: &Path, known: &[PathBuf]) -> Answer<PathBuf> {
    let typed = ui.text("資料夾的完整路徑", "", "例如 D:\\筆記")?;
    checked_folder(&typed, data_dir, known).map_err(|problem| Leave::Failed(problem.into()))
}

/// Windows copies paths in quotes.
fn checked_folder(
    typed: &str,
    data_dir: &Path,
    known: &[PathBuf],
) -> Result<PathBuf, &'static str> {
    let folder = PathBuf::from(typed.trim().trim_matches('"'));
    if !folder.is_absolute() {
        return Err("請填完整路徑");
    }
    let real = folder.canonicalize().map_err(|_| "找不到這個資料夾")?;
    if !real.is_dir() {
        return Err("這不是資料夾");
    }
    let own = data_dir.canonicalize().map_err(|_| "找不到這個資料夾")?;
    if real.starts_with(&own) || own.starts_with(&real) {
        return Err("這個資料夾裡有 Loki 自己的資料，請選別的資料夾");
    }
    if known.contains(&folder) {
        return Err("這個資料夾已經加入");
    }
    Ok(folder)
}

/// An address that wins over the config file, as in the Docker image.
pub fn fixed_listen() -> Option<SocketAddr> {
    RunOptions::from_environment().listen
}

pub fn network(ui: &mut dyn Prompts, data_dir: &Path) -> Answer<()> {
    if let Some(listen) = fixed_listen() {
        return Err(Leave::Failed(format!(
            "這項由環境變數 LOKI_LISTEN 決定，目前是 {listen}"
        )));
    }
    let mut listen = HostConfig::look(data_dir).map_err(failed)?.server.listen;
    let is_open = !listen.ip().is_loopback();
    let lines = [
        "只有這台電腦".to_owned(),
        "私人網路裡的裝置，連線內容沒有加密".to_owned(),
    ];
    let wants_open = ui.choose("誰可以連線", &lines, usize::from(is_open))? == 1;
    if wants_open != is_open {
        listen.set_ip(match wants_open {
            true => Ipv4Addr::UNSPECIFIED.into(),
            false => Ipv4Addr::LOCALHOST.into(),
        });
        set_setting(data_dir, "server.listen", &listen.to_string()).map_err(failed)?;
    }
    if wants_open && starts_with_windows() == Some(false) {
        ui.say("Windows 問起防火牆時，允許「私人網路」");
    }
    Ok(())
}

pub async fn device(ui: &mut dyn Prompts, data_dir: &Path) -> Answer<()> {
    let is_open = device::reach(data_dir).map_err(failed)?.is_open;
    if !is_open {
        ui.say("現在只有這台電腦能連線，要用別的裝置請先到「其他裝置」開放");
    }
    let name = ui.text("裝置名稱", "", "例如 筆電")?;
    if name.is_empty() {
        return Err(Leave::Back);
    }
    let token = device::add(data_dir, &name).await.map_err(failed)?;
    let reach = device::reach(data_dir).map_err(failed)?;
    ui.say(&format!("位址  {}", reach.address));
    ui.say(&format!("權杖  {token}"));
    ui.say("權杖只顯示這一次。在那台裝置打開「設定 → 主機與裝置 → 另一台主機」填入");
    Ok(())
}

#[cfg(not(windows))]
pub fn starts_with_windows() -> Option<bool> {
    None
}

#[cfg(windows)]
pub fn starts_with_windows() -> Option<bool> {
    Some(crate::service::is_installed())
}

#[cfg(not(windows))]
pub fn service(_: &mut dyn Prompts, _: &Path) -> Answer<()> {
    Err(Leave::Failed("只有 Windows 能用".into()))
}

#[cfg(windows)]
pub fn service(ui: &mut dyn Prompts, data_dir: &Path) -> Answer<()> {
    use crate::service::{install, is_administrator, is_installed, uninstall};

    if !is_administrator() {
        return Err(Leave::Failed(
            "需要系統管理員權限。在開始功能表的「終端機」按右鍵，選「以系統管理員身分執行」，\
             再執行 loki-server setup"
                .into(),
        ));
    }
    let lines = [
        "開啟，不必有人登入也會執行".to_owned(),
        "關閉，對話和設定會留下".to_owned(),
    ];
    if ui.choose("隨 Windows 啟動", &lines, usize::from(is_installed()))? == 0 {
        ui.say("正在設定");
        let done = install(data_dir, None).map_err(failed)?;
        ui.say("Loki 已經啟動，之後會隨 Windows 啟動");
        if done.has_icon {
            ui.say("登入後，工作列會有 Loki 的圖示");
        }
    } else if is_installed() {
        for left in uninstall(data_dir).map_err(failed)? {
            ui.say(&format!("請自行刪除 {}", left.display()));
        }
        ui.say("Loki 已經停止，之後不會隨 Windows 啟動");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_folder_of_ones_own_is_opened() {
        let data = tempfile::tempdir().unwrap();
        let notes = tempfile::tempdir().unwrap();
        let check = |typed: &str, known: &[PathBuf]| checked_folder(typed, data.path(), known);
        let path = notes.path().display().to_string();
        assert_eq!(check(&format!("\"{path}\""), &[]).unwrap(), notes.path());
        assert!(check(&path, &[notes.path().to_owned()]).is_err());
        assert!(check("notes", &[]).is_err());
        assert!(check(&format!("{path}/missing"), &[]).is_err());
        assert!(check(&data.path().display().to_string(), &[]).is_err());
        let above = data.path().parent().unwrap().display().to_string();
        assert!(check(&above, &[]).is_err());
    }
}
