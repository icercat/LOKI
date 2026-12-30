//! Device-local preferences. Neither the model nor the host receives these
//! fingerprints, and the webview can only refer to an offer by its opaque id.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, io, path::Path};

const FILE: &str = "remark-preferences.json";
const DAY: i64 = 86_400_000;
const LIMIT: usize = 32;
const READ_ERROR: &str = "無法讀取本機搭話偏好";
const WRITE_ERROR: &str = "無法儲存本機搭話偏好";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Less,
    Wrong,
}

/// A different pairing at the same address is a different device on the host.
/// Never persist the address, credential or an embedded host's rotating token.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Owner([u8; 16]);

impl Owner {
    pub(super) fn current(host: &str) -> Result<Self, &'static str> {
        if host.is_empty() {
            return Ok(Self::for_pair("", ""));
        }
        let token = crate::prefs::load_token().map_err(|_| "無法確認目前的配對裝置")?;
        Ok(Self::for_pair(host, &token))
    }

    fn for_pair(host: &str, token: &str) -> Self {
        let hash = Sha256::new()
            .chain_update(b"loki-remark-preferences\0")
            .chain_update(host)
            .chain_update([0])
            .chain_update(token)
            .finalize();
        Self(hash[..16].try_into().unwrap())
    }
}

/// SimHash of adjacent letters, including Chinese character pairs. Keeping
/// only the majority bits avoids storing searchable fragments of the remark.
fn topic(text: &str) -> [u8; 16] {
    let mut weights = [0_i32; 128];
    let mut previous = '\0';
    for ch in text
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .take(512)
    {
        let hash = Sha256::digest(format!("{previous}{ch}"));
        for (i, weight) in weights.iter_mut().enumerate() {
            *weight += if hash[i / 8] & (1 << (i % 8)) == 0 {
                -1
            } else {
                1
            };
        }
        previous = ch;
    }
    let mut bits = [0; 16];
    for (i, weight) in weights.iter().enumerate() {
        if *weight > 0 {
            bits[i / 8] |= 1 << (i % 8);
        }
    }
    bits
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Scene {
    edges: u64,
    light: u8,
}

impl Scene {
    // A difference hash tolerates small HUD changes. Compare average brightness
    // as well so e.g. a blank dark frame doesn't match a white loading screen.
    fn from_jpeg(jpeg: &[u8]) -> Option<Self> {
        let pixels = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
            .ok()?
            .thumbnail_exact(9, 8)
            .into_luma8()
            .into_raw();
        let mut edges = 0;
        for row in pixels.chunks_exact(9) {
            for pair in row.windows(2) {
                edges = (edges << 1) | u64::from(pair[0].saturating_sub(pair[1]) > 3);
            }
        }
        let light = pixels.iter().map(|&v| u32::from(v)).sum::<u32>() / 72;
        Some(Self {
            edges,
            light: light as u8,
        })
    }

    fn similar(self, other: Self) -> bool {
        self.light.abs_diff(other.light) <= 16 && (self.edges ^ other.edges).count_ones() <= 5
    }
}

pub(super) struct Candidate {
    topic: [u8; 16],
    scene: Option<Scene>,
}

impl Candidate {
    pub(super) fn new(text: &str, jpeg: &[u8]) -> Self {
        Self {
            topic: topic(text),
            scene: Scene::from_jpeg(jpeg),
        }
    }
}

#[derive(Serialize, Deserialize)]
enum Signature {
    Topic([u8; 16]),
    Scene(Scene),
}

#[derive(Serialize, Deserialize)]
struct Rule {
    id: String,
    owner: Owner,
    game: Option<String>,
    at: i64,
    signature: Signature,
}

impl Rule {
    fn kind(&self) -> Kind {
        match self.signature {
            Signature::Topic(_) => Kind::Less,
            Signature::Scene(_) => Kind::Wrong,
        }
    }

    fn until(&self) -> i64 {
        self.at.saturating_add(match self.kind() {
            Kind::Less => 7 * DAY,
            Kind::Wrong => DAY,
        })
    }

    fn matches(&self, candidate: &Candidate) -> bool {
        match self.signature {
            Signature::Topic(bits) => {
                bits.iter()
                    .zip(candidate.topic)
                    .map(|(a, b)| (a ^ b).count_ones())
                    .sum::<u32>()
                    <= 30
            }
            Signature::Scene(scene) => candidate.scene.is_some_and(|other| scene.similar(other)),
        }
    }
}

/// Deliberately separate from Rule: no signatures or host identifiers in IPC.
#[derive(Serialize)]
pub(crate) struct Preference {
    id: String,
    kind: Kind,
    game: Option<String>,
    at: i64,
    until: i64,
}

pub(super) struct Rules {
    owner: Owner,
    entries: Vec<Rule>,
}

impl Rules {
    pub(super) fn load(dir: &Path, owner: Owner, now: i64) -> Result<Self, &'static str> {
        let path = dir.join(FILE);
        let mut entries: Vec<Rule> = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Ok(meta) if meta.is_file() && meta.len() <= 128 * 1024 => {
                serde_json::from_slice(&fs::read(path).map_err(|_| READ_ERROR)?)
                    .map_err(|_| READ_ERROR)?
            }
            _ => return Err(READ_ERROR),
        };
        entries.retain(|rule| rule.at <= now && now < rule.until());
        Ok(Self { owner, entries })
    }

    pub(super) fn filtered(&self, game: Option<&str>, candidate: &Candidate) -> Option<Kind> {
        self.entries
            .iter()
            .find(|rule| {
                rule.owner == self.owner && rule.game.as_deref() == game && rule.matches(candidate)
            })
            .map(Rule::kind)
    }

    pub(super) fn list(&self) -> Vec<Preference> {
        self.entries
            .iter()
            .filter(|rule| rule.owner == self.owner)
            .map(|rule| Preference {
                id: rule.id.clone(),
                kind: rule.kind(),
                game: rule.game.clone(),
                at: rule.at,
                until: rule.until(),
            })
            .collect()
    }

    pub(super) fn add(
        &mut self,
        kind: Kind,
        game: Option<String>,
        candidate: &Candidate,
        now: i64,
    ) -> Result<(), &'static str> {
        let signature = match kind {
            Kind::Less => Signature::Topic(candidate.topic),
            Kind::Wrong => Signature::Scene(candidate.scene.ok_or("無法辨識這張畫面的特徵")?),
        };
        let mut count = 0;
        self.entries.retain(|rule| {
            if rule.owner != self.owner {
                return true;
            }
            count += 1;
            count < LIMIT
        });
        self.entries.insert(
            0,
            Rule {
                id: uuid::Uuid::new_v4().to_string(),
                owner: self.owner,
                game,
                at: now,
                signature,
            },
        );
        self.entries.truncate(4 * LIMIT);
        Ok(())
    }

    pub(super) fn undo(&mut self, id: &str) -> Result<(), &'static str> {
        let before = self.entries.len();
        self.entries
            .retain(|rule| rule.owner != self.owner || rule.id != id);
        (before != self.entries.len())
            .then_some(())
            .ok_or("這項偏好已失效，請重新整理")
    }

    pub(super) fn save(&self, dir: &Path) -> Result<(), &'static str> {
        fs::create_dir_all(dir).map_err(|_| WRITE_ERROR)?;
        let mut draft = tempfile::NamedTempFile::new_in(dir).map_err(|_| WRITE_ERROR)?;
        serde_json::to_writer(&mut draft, &self.entries).map_err(|_| WRITE_ERROR)?;
        draft.as_file().sync_all().map_err(|_| WRITE_ERROR)?;
        draft.persist(dir.join(FILE)).map_err(|_| WRITE_ERROR)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, Luma, codecs::jpeg::JpegEncoder};

    fn scene(left: u8, right: u8, cursor: bool) -> Vec<u8> {
        let frame = GrayImage::from_fn(320, 180, |x, y| {
            Luma([
                if cursor && (170..179).contains(&x) && (50..60).contains(&y) {
                    255
                } else if x < 160 {
                    left
                } else {
                    right
                },
            ])
        });
        let mut bytes = Vec::new();
        JpegEncoder::new(&mut bytes).encode_image(&frame).unwrap();
        bytes
    }

    #[test]
    fn similar_words_and_misread_scenes_use_independent_filters() {
        let dir = tempfile::tempdir().unwrap();
        let owner = Owner::for_pair("wss://host", "pair");
        let mut rules = Rules::load(dir.path(), owner, 0).unwrap();
        let text = "又在遊戲裡整理這些滿出來的背包了！";
        let first = Candidate::new(text, &scene(180, 20, false));
        let same_scene = Candidate::new("好險，趕上最後一班車", &scene(185, 20, true));
        let same_topic = Candidate::new(
            "又在遊戲裡整理這些滿出來的背包了嗎？",
            &scene(20, 180, false),
        );
        rules.add(Kind::Less, None, &first, 0).unwrap();
        rules
            .add(Kind::Wrong, Some("mc".into()), &first, 0)
            .unwrap();
        rules.save(dir.path()).unwrap();
        let mut rules = Rules::load(dir.path(), owner, DAY - 1).unwrap();
        assert_eq!(rules.filtered(None, &same_topic), Some(Kind::Less));
        assert_eq!(rules.filtered(None, &same_scene), None);
        assert_eq!(rules.filtered(Some("mc"), &same_topic), None);
        assert_eq!(rules.filtered(Some("mc"), &same_scene), Some(Kind::Wrong));
        assert_eq!(rules.filtered(Some("hsr"), &same_scene), None);
        assert_eq!(Rules::load(dir.path(), owner, DAY).unwrap().list().len(), 1);
        assert!(
            Rules::load(dir.path(), owner, 7 * DAY)
                .unwrap()
                .list()
                .is_empty()
        );
        let id = rules.list()[0].id.clone();
        rules.undo(&id).unwrap();
        assert!(rules.undo(&id).is_err());
        rules.save(dir.path()).unwrap();
        let rules = Rules::load(dir.path(), owner, DAY - 1).unwrap();
        assert_eq!(rules.filtered(Some("mc"), &same_scene), None);
        assert_eq!(rules.filtered(None, &same_topic), Some(Kind::Less));
    }

    #[test]
    fn storage_and_ipc_do_not_reveal_the_source_or_cross_pairings() {
        let dir = tempfile::tempdir().unwrap();
        let host = "wss://private-host";
        let owner = Owner::for_pair(host, "private-device");
        let mut rules = Rules::load(dir.path(), owner, 0).unwrap();
        let candidate = Candidate::new("私人內容", &scene(30, 200, false));
        rules.add(Kind::Wrong, None, &candidate, 0).unwrap();
        rules.add(Kind::Less, None, &candidate, 0).unwrap();
        rules.save(dir.path()).unwrap();
        let data = fs::read_to_string(dir.path().join(FILE)).unwrap();
        for raw in [
            host,
            "private-device",
            "私人內容",
            "jpeg",
            "base64",
            "picture",
        ] {
            assert!(!data.contains(raw));
        }
        let view = serde_json::to_string(&rules.list()).unwrap();
        for private in ["owner", "signature", "edges", "topic"] {
            assert!(!view.contains(private));
        }
        for other in [
            Owner::for_pair(host, "new-device"),
            Owner::for_pair("other", "private-device"),
            Owner::for_pair("", ""),
        ] {
            let mut separate = Rules::load(dir.path(), other, 1).unwrap();
            assert!(separate.list().is_empty());
            assert_eq!(separate.filtered(None, &candidate), None);
            assert!(separate.undo(&rules.list()[0].id).is_err());
        }
    }
}
