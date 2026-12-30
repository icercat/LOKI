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
    fn channel(&self, version: &Version) -> Channel {
        if self.prerelease || !version.pre.is_empty() {
            Channel::Preview
        } else {
            Channel::Stable
        }
    }

    fn asset(&self, name: &str) -> Result<&ListedAsset, String> {
        let mut matches = self.assets.iter().filter(|asset| asset.name == name);
        let asset = matches.next().ok_or("GitHub 缺少更新附件")?;
        if matches.next().is_some() || asset.state != "uploaded" {
            return Err("GitHub 更新附件重複或尚未上傳完成".into());
        }
        Ok(asset)
    }

    fn verify(&self, version: &Version, release: &Release) -> Result<(), String> {
        if self.channel(version) != release.channel {
            return Err("GitHub 發行通道與更新清單不符".into());
        }
        for (_, asset) in release.signed.assets() {
            self.asset(&asset.name)?.verify(asset.size, &asset.sha256)?;
        }
        Ok(())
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

fn newest(
    listings: Vec<Listing>,
    current: &Version,
    channel: Channel,
) -> Option<(Version, Listing)> {
    listings
        .into_iter()
        .filter_map(|listing| {
            let version = line_version(listing.tag_name.strip_prefix('v')?).ok()?;
            if listing.draft || &version <= current || !channel.accepts(listing.channel(&version)) {
                return None;
            }
            Some((version, listing))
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
    format!("https://github.com/{PROJECT}/releases/download/v{version}/{name}")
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
    let Some((version, listing)) = newest(listings, &current, channel) else {
        return Ok(None);
    };
    let manifest = listing.asset(MANIFEST)?;
    if !(1..=MAX_ENVELOPE as u64).contains(&manifest.size) {
        return Err("GitHub 更新清單大小異常".into());
    }
    let bytes = fetch(&client, asset_url(&version, MANIFEST), manifest.size).await?;
    manifest.verify(bytes.len() as u64, &sha256(&bytes))?;
    let release = verify_manifest(&bytes, &version.to_string(), channel, package)?;
    listing.verify(&version, &release)?;
    Ok(Some(release))
}

/// 下載已簽署的新版套件，僅在大小及 SHA-256 皆相符時回傳內容。
pub async fn download(release: &Release) -> Result<Vec<u8>, String> {
    release.ensure_unchanged()?;
    let version = line_version(&release.version)?;
    if version <= line_version(CURRENT)? {
        return Err("只能下載比目前更新的版本".into());
    }
    fetch_package(release, &version).await
}

pub async fn download_previous_desktop() -> Result<Vec<u8>, String> {
    let previous = super::previous_desktop()?;
    fetch_package(&previous, &line_version(&previous.version)?).await
}

async fn fetch_package(release: &Release, version: &Version) -> Result<Vec<u8>, String> {
    let client = client(Duration::from_secs(300))?;
    let bytes = fetch(&client, asset_url(version, &release.name), release.size).await?;
    verify_bytes(release, &bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{Asset, tests::stable_release};

    fn listing(tag: &str) -> Listing {
        Listing {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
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
        let current = Version::new(0, 3, 9);
        let excluded = [
            "v4.0.0",
            "v0.4.0",
            "v0.3.9",
            "v0.3.8",
            "0.3.99",
            "v0.3.99+other",
        ];
        assert!(newest(excluded.map(listing).into(), &current, Channel::Preview).is_none());
        let candidates = || {
            let mut draft = listing("v0.3.99");
            draft.draft = true;
            let mut preview = listing("v0.3.12");
            preview.prerelease = true;
            vec![
                draft,
                preview,
                listing("v0.3.11-beta.1"),
                listing("v0.3.10"),
                listing("v4.0.0"),
            ]
        };
        let choose = |listings, channel| newest(listings, &current, channel).unwrap().0;
        assert_eq!(
            choose(candidates(), Channel::Stable),
            Version::new(0, 3, 10)
        );
        assert_eq!(
            choose(candidates(), Channel::Preview),
            Version::new(0, 3, 12)
        );
        let mut releases = candidates();
        releases.push(listing("v0.3.13"));
        assert_eq!(choose(releases, Channel::Preview), Version::new(0, 3, 13));
    }

    #[test]
    fn listed_assets_must_be_unique_complete_and_match_the_signed_release() {
        let release = stable_release(Package::Server);
        let version = line_version(&release.version).unwrap();
        let mut entry = listing(&format!("v{version}"));
        let asset = |asset: &Asset| ListedAsset {
            name: asset.name.clone(),
            state: "uploaded".into(),
            size: asset.size,
            digest: Some(format!("sha256:{}", asset.sha256)),
        };
        entry.assets.push(asset(&release.signed.desktop));
        assert!(entry.asset(MANIFEST).is_err());
        assert!(entry.verify(&version, &release).is_err());
        let server = release.signed.server.as_ref().unwrap();
        entry.assets.push(asset(server));
        entry.verify(&version, &release).unwrap();
        entry.prerelease = true;
        assert!(entry.verify(&version, &release).is_err());
        entry.prerelease = false;
        entry.assets[1].digest = Some(format!("sha256:{}", "0".repeat(64)));
        assert!(entry.verify(&version, &release).is_err());
        entry.assets[1].digest = None;
        entry.verify(&version, &release).unwrap();
        entry.assets[1].size += 1;
        assert!(entry.verify(&version, &release).is_err());
        entry.assets[1].size -= 1;
        entry.assets.push(asset(server));
        assert!(entry.verify(&version, &release).is_err());
    }

    #[test]
    fn fixed_paths_and_exact_https_redirect_hosts() {
        let version = Version::new(0, 3, 19);
        assert_eq!(
            asset_url(&version, MANIFEST),
            "https://github.com/icercat/LOKI/releases/download/v0.3.19/loki-update.json"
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
