//! Windows 更新共用的版本規則、簽章與檔案驗證。

mod github;

use base64::{Engine, engine::general_purpose::STANDARD};
use ring::signature::{ED25519, UnparsedPublicKey};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use github::{check, download, download_previous_desktop};

const PROJECT: &str = "icercat/LOKI";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_ENVELOPE: usize = 32 * 1024;
const MAX_PAYLOAD: usize = 16 * 1024;
const MAX_PACKAGE: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    Preview,
}

impl Channel {
    fn accepts(self, channel: Self) -> bool {
        self == Self::Preview || channel == Self::Stable
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Package {
    Desktop,
    Server,
}

impl Package {
    fn filename(self, version: &str) -> String {
        match self {
            Self::Desktop => format!("Loki_{version}_x64-setup.exe"),
            Self::Server => format!("Loki-Server_{version}_x64.zip"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub channel: Channel,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    // 公開欄位可由呼叫端修改，下載及驗證時須比對原始簽章涵蓋的內容。
    signed: Manifest,
    package: Package,
}

impl Release {
    fn ensure_unchanged(&self) -> Result<(), String> {
        let asset = self.signed.asset(self.package)?;
        if self.version != self.signed.version
            || self.channel != self.signed.channel
            || self.name != asset.name
            || self.size != asset.size
            || self.sha256 != asset.sha256
        {
            return Err("更新資訊與已簽署的清單不符".into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    payload: String,
    signature: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: u8,
    project: String,
    line: String,
    channel: Channel,
    version: String,
    desktop: Asset,
    // Schema 1 included a separate server ZIP. Schema 2 is desktop only.
    server: Option<Asset>,
}

impl Manifest {
    fn asset(&self, package: Package) -> Result<&Asset, String> {
        match package {
            Package::Desktop => Ok(&self.desktop),
            Package::Server => self
                .server
                .as_ref()
                .ok_or_else(|| "此版本僅提供桌面版".into()),
        }
    }

    fn assets(&self) -> impl Iterator<Item = (Package, &Asset)> {
        std::iter::once((Package::Desktop, &self.desktop))
            .chain(self.server.iter().map(|asset| (Package::Server, asset)))
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asset {
    name: String,
    sha256: String,
    size: u64,
}

fn line_version(value: &str) -> Result<Version, String> {
    // 排除建置中繼資料，以免同一版本有不同標籤或被當成升級。
    if value.len() <= 64
        && let Ok(version) = Version::parse(value)
        && version.major == 0
        && version.minor == 3
        && version.build.is_empty()
    {
        return Ok(version);
    }
    Err("只支援 0.3.x 系列的更新".into())
}

/// 驗證指定版本的簽章及套件資訊。允許用目前版本核對剛封裝的檔案。
pub fn verify_manifest(
    envelope: &[u8],
    expected_version: &str,
    channel: Channel,
    package: Package,
) -> Result<Release, String> {
    verify_with_key(
        envelope,
        expected_version,
        channel,
        package,
        include_str!("update-key.pub").trim(),
    )
}

fn verify_with_key(
    envelope: &[u8],
    expected_version: &str,
    channel: Channel,
    package: Package,
    public_key: &str,
) -> Result<Release, String> {
    if line_version(expected_version)? < line_version(CURRENT)? {
        return Err("不允許降級至較舊的版本".into());
    }
    validate_signature(envelope, expected_version, channel, package, public_key)
}

/// Recovery has no user-selected version, URL, public key or manifest. Keep
/// the last audited release pinned separately from the normal update path.
pub fn previous_desktop() -> Result<Release, String> {
    let mut previous = line_version(CURRENT)?;
    if !previous.pre.is_empty() || previous.patch == 0 {
        return Err("測試版本不支援穩定版復原".into());
    }
    previous.patch -= 1;
    validate_signature(
        include_bytes!("update/previous-desktop.json"),
        &previous.to_string(),
        Channel::Stable,
        Package::Desktop,
        include_str!("update-key.pub").trim(),
    )
}

fn validate_signature(
    envelope: &[u8],
    expected_version: &str,
    channel: Channel,
    package: Package,
    public_key: &str,
) -> Result<Release, String> {
    let version = line_version(expected_version)?;
    if envelope.len() > MAX_ENVELOPE {
        return Err("更新清單過大".into());
    }
    let envelope: Envelope = serde_json::from_slice(envelope).map_err(|_| "更新清單格式錯誤")?;
    let payload = STANDARD
        .decode(envelope.payload)
        .map_err(|_| "更新清單編碼錯誤")?;
    if payload.len() > MAX_PAYLOAD {
        return Err("更新清單內容過大".into());
    }
    let key = STANDARD
        .decode(public_key)
        .map_err(|_| "更新公鑰格式錯誤")?;
    let signature = STANDARD
        .decode(envelope.signature)
        .map_err(|_| "更新簽章格式錯誤")?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&payload, &signature)
        .map_err(|_| "更新清單簽章驗證失敗")?;

    let signed: Manifest = serde_json::from_slice(&payload).map_err(|_| "更新清單內容格式錯誤")?;
    if !matches!((signed.schema, &signed.server), (1, Some(_)) | (2, None))
        || signed.project != PROJECT
        || signed.line != "0.3"
        || signed.version != expected_version
    {
        return Err("更新清單的格式版本、專案或版本不符".into());
    }
    if !channel.accepts(signed.channel)
        || (signed.channel == Channel::Stable && !version.pre.is_empty())
    {
        return Err("更新清單的發行通道不符".into());
    }
    for (kind, asset) in signed.assets() {
        if asset.name != kind.filename(expected_version)
            || !(1..=MAX_PACKAGE).contains(&asset.size)
            || asset.sha256.len() != 64
            || !asset
                .sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err("更新清單的檔名、大小或 SHA-256 格式錯誤".into());
        }
    }
    let asset = signed.asset(package)?;
    Ok(Release {
        version: signed.version.clone(),
        channel: signed.channel,
        name: asset.name.clone(),
        size: asset.size,
        sha256: asset.sha256.clone(),
        signed,
        package,
    })
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// 安裝前也可用同一份清單重新驗證暫存檔。
pub fn verify_bytes(release: &Release, bytes: &[u8]) -> Result<(), String> {
    release.ensure_unchanged()?;
    if bytes.len() as u64 != release.size || sha256(bytes) != release.sha256 {
        return Err("更新檔案的大小或 SHA-256 驗證失敗".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
