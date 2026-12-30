//! 只從固定的 GitHub 專案取得清單及套件。忽略回應內的下載網址與分頁連結。

use std::time::Duration;

use reqwest::{Client, StatusCode, Url, redirect::Policy};
use semver::Version;
use serde::Deserialize;

use super::{
    CURRENT, Channel, MAX_ENVELOPE, PROJECT, Package, Release, line_version, sha256, verify_bytes,
    verify_manifest,
};

const MANIFEST: &str = "loki-update.json";
const TAG_PREFIX: &str = "omni-v";
const PER_PAGE: usize = 100;
const MAX_PAGES: usize = 3;
const MAX_PAGE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Deserialize)]
struct Listing {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<ListedAsset>,
}

#[derive(Deserialize)]
struct ListedAsset {
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
}

impl ListedAsset {
    fn verify(&self, size: u64, sha256: &str) -> Result<(), String> {
        if self.size != size
            || self
                .digest
                .as_deref()
                .is_some_and(|digest| digest.strip_prefix("sha256:") != Some(sha256))
        {
            return Err("GitHub 附件的大小或 SHA-256 不符".into());
        }
        Ok(())
    }
}

impl Listing {
    fn preview_version(&self) -> Option<Version> {
        if self.draft || !self.prerelease {
            return None;
        }
        line_version(self.tag_name.strip_prefix(TAG_PREFIX)?).ok()
    }

    fn asset(&self, name: &str) -> Result<&ListedAsset, String> {
        let mut matches = self.assets.iter().filter(|asset| asset.name == name);
        let asset = matches.next().ok_or("GitHub 缺少更新附件")?;
        if matches.next().is_some() || asset.state != "uploaded" {
            return Err("GitHub 更新附件重複或尚未上傳完成".into());
        }
        Ok(asset)
    }

    fn verify(&self, release: &Release) -> Result<(), String> {
        if release.channel != Channel::Preview
            || self
                .preview_version()
                .is_none_or(|v| v.to_string() != release.version)
        {
            return Err("GitHub 發行通道與更新清單不符".into());
        }
        let asset = &release.signed.desktop;
        self.asset(&asset.name)?.verify(asset.size, &asset.sha256)
    }
}

fn parse_page(bytes: &[u8]) -> Result<Vec<Listing>, String> {
    let results: Vec<Listing> =
        serde_json::from_slice(bytes).map_err(|_| "GitHub 發行清單格式錯誤")?;
    if results.len() > PER_PAGE {
        return Err("GitHub 發行清單超過每頁筆數限制".into());
    }
    Ok(results)
}

fn newest(listings: Vec<Listing>, current: &Version) -> Option<(Version, Listing)> {
    listings
        .into_iter()
        .filter_map(|listing| {
            let version = listing.preview_version()?;
            (&version > current).then_some((version, listing))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
}

fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some(
                "api.github.com"
                    | "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        )
}

fn network(error: reqwest::Error) -> String {
    // CDN 的重新導向網址可能含有暫時性憑證。
    if error.is_timeout() {
        "連線至 GitHub 逾時".into()
    } else if error.is_redirect() {
        "已拒絕 GitHub 的重新導向".into()
    } else {
        "無法從 GitHub 取得更新，請稍後再試".into()
    }
}

fn client(timeout: Duration) -> Result<Client, String> {
    Client::builder()
        .user_agent(concat!("LOKI/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .referer(false)
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() <= 5 && allowed(attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("更新網址不受信任或重新導向次數過多")
            }
        }))
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(20))
        .timeout(timeout)
        .build()
        .map_err(network)
}

fn asset_url(version: &Version, name: &str) -> String {
    format!("https://github.com/{PROJECT}/releases/download/{TAG_PREFIX}{version}/{name}")
}

async fn fetch(client: &Client, url: String, limit: u64) -> Result<Vec<u8>, String> {
    let mut response = client.get(url).send().await.map_err(network)?;
    if response.status() != StatusCode::OK {
        return Err(format!(
            "GitHub 更新請求失敗（HTTP {}）",
            response.status().as_u16()
        ));
    }
    if response.content_length().is_some_and(|size| size > limit) {
        return Err("更新資料超過大小限制".into());
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(limit as usize)
        .map_err(|_| "記憶體不足，無法下載更新")?;
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if bytes.len() as u64 + chunk.len() as u64 > limit {
            return Err("更新資料超過大小限制".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// 在公開發行清單中選出最新的相容版本，驗證失敗時不回退到其他版本。
pub async fn check(channel: Channel, package: Package) -> Result<Option<Release>, String> {
    if channel != Channel::Preview || package != Package::Desktop {
        return Ok(None);
    }
    let current = line_version(CURRENT)?;
    let client = client(Duration::from_secs(30))?;
    let mut listings = Vec::new();
    for page in 1..=MAX_PAGES {
        let url = format!(
            "https://api.github.com/repos/{PROJECT}/releases?per_page={PER_PAGE}&page={page}"
        );
        let bytes = fetch(&client, url, MAX_PAGE_BYTES).await?;
        let results = parse_page(&bytes)?;
        let count = results.len();
        listings.extend(results);
        if count < PER_PAGE {
            break;
        }
    }
    let Some((version, listing)) = newest(listings, &current) else {
        return Ok(None);
    };
    let manifest = listing.asset(MANIFEST)?;
    if !(1..=MAX_ENVELOPE as u64).contains(&manifest.size) {
        return Err("GitHub 更新清單大小異常".into());
    }
    let bytes = fetch(&client, asset_url(&version, MANIFEST), manifest.size).await?;
    manifest.verify(bytes.len() as u64, &sha256(&bytes))?;
    let release = verify_manifest(&bytes, &version.to_string(), channel, package)?;
    listing.verify(&release)?;
    Ok(Some(release))
}

/// 下載已簽署的新版套件，僅在大小及 SHA-256 皆相符時回傳內容。
pub async fn download(release: &Release) -> Result<Vec<u8>, String> {
    release.ensure_unchanged()?;
    let version = line_version(&release.version)?;
    if version <= line_version(CURRENT)? {
        return Err("只能下載比目前更新的版本".into());
    }
    let client = client(Duration::from_secs(300))?;
    let bytes = fetch(&client, asset_url(&version, &release.name), release.size).await?;
    verify_bytes(release, &bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::tests::preview_release;

    fn listing(tag: &str) -> Listing {
        Listing {
            tag_name: tag.into(),
            draft: false,
            prerelease: true,
            assets: Vec::new(),
        }
    }

    #[test]
    fn page_limits_apply_even_to_small_entries() {
        let entry = serde_json::json!({
            "tag_name": "v0.3.20", "draft": false, "prerelease": false, "assets": []
        });
        let page = |n| serde_json::to_vec(&vec![entry.clone(); n]).unwrap();
        assert_eq!(parse_page(&page(PER_PAGE)).unwrap().len(), PER_PAGE);
        assert!(parse_page(&page(PER_PAGE + 1)).is_err());
    }

    #[test]
    fn selection_filters_before_fetching_and_orders_by_semver() {
        let current = line_version("0.3.25-omni.1").unwrap();
        let excluded = [
            "v0.3.99",
            "v0.3.99-omni.1",
            "0.3.99-omni.1",
            "qwen-v0.3.99-qwen.1",
            "qwen-v0.3.99-omni.1",
            "omni-v0.3.99-qwen.1",
            "omni-v0.3.99-omni.01",
            "omni-v0.3.99-omni.1.2",
            "omni-v0.3.99",
            "omni-v0.3.99-beta.1",
            "omni-v0.4.0-omni.1",
            "omni-v0.3.25-omni.1",
            "omni-v0.3.24-omni.9",
            "omni-v0.3.99-omni.1+other",
        ];
        assert!(newest(excluded.map(listing).into(), &current).is_none());
        let mut draft = listing("omni-v0.3.99-omni.1");
        draft.draft = true;
        let mut regular = listing("omni-v0.3.98-omni.1");
        regular.prerelease = false;
        let candidates = vec![
            draft,
            regular,
            listing("omni-v0.3.25-omni.2"),
            listing("omni-v0.3.25-omni.10"),
        ];
        let (version, entry) = newest(candidates, &current).unwrap();
        assert_eq!(version.to_string(), "0.3.25-omni.10");
        assert_eq!(entry.tag_name, "omni-v0.3.25-omni.10");
    }

    #[test]
    fn listed_assets_must_be_unique_complete_and_match_the_signed_release() {
        let release = preview_release();
        let mut entry = listing(&format!("omni-v{}", release.version));
        let asset = &release.signed.desktop;
        let listed = || ListedAsset {
            name: asset.name.clone(),
            state: "uploaded".into(),
            size: asset.size,
            digest: Some(format!("sha256:{}", asset.sha256)),
        };
        assert!(entry.asset(MANIFEST).is_err());
        assert!(entry.verify(&release).is_err());
        entry.assets.push(listed());
        entry.verify(&release).unwrap();
        entry.tag_name = format!("qwen-v{}", release.version);
        assert!(entry.verify(&release).is_err());
        entry.tag_name = format!("omni-v{}", release.version);
        entry.prerelease = false;
        assert!(entry.verify(&release).is_err());
        entry.prerelease = true;
        entry.assets[0].digest = Some(format!("sha256:{}", "0".repeat(64)));
        assert!(entry.verify(&release).is_err());
        entry.assets[0].digest = None;
        entry.verify(&release).unwrap();
        entry.assets[0].size += 1;
        assert!(entry.verify(&release).is_err());
        entry.assets[0].size -= 1;
        entry.assets[0].state = "new".into();
        assert!(entry.verify(&release).is_err());
        entry.assets[0] = listed();
        entry.assets.push(listed());
        assert!(entry.verify(&release).is_err());
    }

    #[test]
    fn fixed_paths_and_exact_https_redirect_hosts() {
        let version = line_version("0.3.25-omni.1").unwrap();
        assert_eq!(
            asset_url(&version, MANIFEST),
            "https://github.com/icercat/LOKI/releases/download/omni-v0.3.25-omni.1/loki-update.json"
        );
        for url in [
            "https://api.github.com/",
            "https://github.com/",
            "https://release-assets.githubusercontent.com/file",
        ] {
            assert!(allowed(&Url::parse(url).unwrap()));
        }
        for url in [
            "http://github.com/",
            "https://github.com:8443/",
            "https://user@github.com/",
            "https://github.com.example.org/",
            "https://example.githubusercontent.com/",
            "https://127.0.0.1/",
        ] {
            assert!(!allowed(&Url::parse(url).unwrap()), "{url}");
        }
    }
}
