//! A theme is a folder that turns Loki into someone else: a name, colours, a
//! personality, and a character with the prompt that draws it.

mod icon;
mod sheet;

use std::{
    collections::BTreeMap,
    fs,
    io::{self, Cursor},
    path::PathBuf,
};

use image::ImageReader;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[cfg(test)]
pub(crate) use sheet::sample_picture;

pub const BUILT_IN: &str = "loki";
const FOLDER: &str = "themes";
const MANIFEST: &str = "theme.json";
const PERSONALITY: &str = "personality.md";
const PROMPT: &str = "avatar-prompt.md";
const SHEET: &str = "sheet.png";
const APPEARANCE_MARK: &str = "{appearance}";

const CLASSIC: &str = "loki-classic";
const CLASSIC_THEME: &str = include_str!("../../themes/classic/theme.json");
const CLASSIC_SHEET: &[u8] = include_bytes!("../../themes/classic/sheet-complete.png");

// Every built-in is read-only. The three companion sheets use the same
// animation timings as the original, with their own artwork and palette.
struct Companion {
    id: &'static str,
    name: &'static str,
    appearance: &'static str,
    accent: &'static str,
    sheet: &'static [u8],
}

const COMPANIONS: &[Companion] = &[
    Companion {
        id: "frostey-rabbit",
        name: "冰霜月兔",
        appearance: "A chibi human girl with long wavy blush pink hair, soft white lop rabbit ears, red eyes, sapphire roses and navy ribbons. A navy frilled dress, white puff sleeves, opaque white stockings and dark Mary Janes. Soft pastel shading and a teasing smile.",
        accent: "#efa9cf",
        sheet: include_bytes!("../../../src/avatar/forms/rabbit-sheet.png"),
    },
    Companion {
        id: "loki-night-owl",
        name: "夜巡鴞",
        appearance: "A round midnight owl with icy blue feather tufts, small golden horns, a heart-shaped white face, amber eyes, tiny gold talons and a crescent pendant. Its expressive wings cover its beak when it laughs.",
        accent: "#89c6ff",
        sheet: include_bytes!("../../../src/avatar/forms/owl-sheet.png"),
    },
    Companion {
        id: "loki-frostfire",
        name: "霜焰幼龍",
        appearance: "A small midnight dragon with curved golden horns, amber eyes, a little fang, a pale segmented belly, cyan bat wings, a crescent pendant and a curling tail tipped with an icy flame.",
        accent: "#75e4e7",
        sheet: include_bytes!("../../../src/avatar/forms/dragon-sheet.png"),
    },
];

fn companion(id: &str) -> Option<&'static Companion> {
    COMPANIONS.iter().find(|form| form.id == id)
}

fn builtin_ids() -> impl Iterator<Item = &'static str> {
    [BUILT_IN, CLASSIC]
        .into_iter()
        .chain(COMPANIONS.iter().map(|form| form.id))
}

fn is_builtin(id: &str) -> bool {
    builtin_ids().any(|known| id == known)
}

const LOKI: &str = include_str!("../../themes/loki/theme.json");
const LOKI_SHEET: &[u8] = include_bytes!("../../themes/loki/sheet-complete.png");
const DEFAULT_PROMPT: &str = include_str!("../../themes/avatar-prompt.md");

pub const MAX_IMAGE_BYTES: u64 = 12 * 1024 * 1024;
const MAX_TEXT_BYTES: u64 = 64 * 1024;
const MAX_NAME_CHARS: usize = 24;
const MAX_VOICE_CHARS: usize = 200;
const MAX_APPEARANCE_CHARS: usize = 2_000;
const MAX_SIDE: u32 = 1024;
const MAX_FRAMES: u32 = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub name: String,
    /// What the character looks like, in the words given to the image model.
    #[serde(default)]
    pub appearance: String,
    /// What the character sounds like, for voices made from a description.
    #[serde(default)]
    pub voice: String,
    pub colors: Colors,
    /// Without one, the built-in character is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<Avatar>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Colors {
    pub light: Palette,
    pub dark: Palette,
}

/// Everything else on screen is mixed from these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Palette {
    pub accent: String,
    pub ground: String,
    pub ink: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Avatar {
    pub image: String,
    pub frame: Frame,
    /// Only `idle` is required. Older sheets and custom themes can have fewer actions.
    pub actions: BTreeMap<String, Action>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub row: u32,
    pub frames: u32,
    pub fps: f32,
    #[serde(rename = "loop")]
    pub repeats: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Theme {
    pub id: String,
    pub built_in: bool,
    #[serde(flatten)]
    pub manifest: Manifest,
    /// `None` means the personality file in the data folder.
    pub personality: Option<String>,
    /// The whole text for an image model.
    pub avatar_prompt: String,
}

#[derive(Debug, Deserialize)]
pub struct Draft {
    /// `None` makes a new theme.
    pub id: Option<String>,
    pub name: String,
    pub appearance: String,
    pub voice: String,
    pub personality: String,
    pub colors: Colors,
}

pub struct Themes {
    folder: PathBuf,
}

fn built_in_manifest() -> Manifest {
    serde_json::from_str(LOKI).expect("checked by a test")
}

fn dimensions(bytes: &[u8]) -> Result<(u32, u32), String> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| format!("無法讀取角色圖：{error}"))?;
    reader
        .into_dimensions()
        .map_err(|error| format!("無法讀取角色圖：{error}"))
}

/// Previews and saved drafts use the same timing. Only the cut image tells us
/// which prompt was used, since a theme may supply its own older template.
pub fn sheet_timing(png: &[u8]) -> Result<Avatar, String> {
    let (width, height) = dimensions(png)?;
    if width != sheet::COLUMNS * sheet::WIDTH
        || ![
            sheet::LEGACY_ROWS * sheet::HEIGHT,
            sheet::ROWS * sheet::HEIGHT,
        ]
        .contains(&height)
    {
        return Err("切好的角色圖需要 4 欄，每個動作一排，共 7 排或 16 排".into());
    }
    let mut avatar = built_in_manifest().avatar.expect("checked by a test");
    avatar.image = SHEET.to_owned();
    avatar.fit(width, height)?;
    Ok(avatar)
}

/// The whole text for an image model.
pub fn drawing_prompt(appearance: &str) -> Result<String, String> {
    let appearance = appearance.trim();
    if appearance.is_empty() {
        return Err("請先描述角色的樣子".into());
    }
    if appearance.chars().count() > MAX_APPEARANCE_CHARS {
        return Err(format!("外觀最多 {MAX_APPEARANCE_CHARS} 個字"));
    }
    Ok(DEFAULT_PROMPT.replacen(APPEARANCE_MARK, appearance, 1))
}

/// Cuts a picture made with the prompt into clean frames, as a PNG.
pub fn cut_sheet(picture: &[u8]) -> Result<Vec<u8>, String> {
    if picture.len() as u64 > MAX_IMAGE_BYTES {
        return Err("圖片超過 12 MB".into());
    }
    let png = sheet::cut(picture)?;
    if png.len() as u64 > MAX_IMAGE_BYTES {
        return Err("切好的角色圖超過 12 MB，請減少紋理或簡化配色".into());
    }
    Ok(png)
}

/// A fresh Codex drawing always uses the current prompt. Only imports and
/// existing drafts may intentionally contain the old seven actions.
pub fn cut_generated_sheet(picture: &[u8]) -> Result<Vec<u8>, String> {
    let png = cut_sheet(picture)?;
    if dimensions(&png)?.1 != sheet::HEIGHT * sheet::ROWS {
        return Err("Codex 畫出的動作不齊全，請重新產生 8 欄 8 排的角色圖".into());
    }
    Ok(png)
}

fn unsaved(error: &io::Error) -> String {
    format!("無法儲存主題：{error}")
}

/// A link in someone else's theme could lead to the keys beside it.
pub fn plain_size(path: &std::path::Path) -> Option<u64> {
    let about = fs::symlink_metadata(path).ok()?;
    about.is_file().then_some(about.len())
}

/// `None` when there is no such file. One that is there but cannot be used is
/// an error, so it is never mistaken for an empty one and replaced.
fn read_text(path: &std::path::Path) -> Result<Option<String>, String> {
    if fs::symlink_metadata(path).is_err() {
        return Ok(None);
    }
    plain_size(path)
        .filter(|size| *size <= MAX_TEXT_BYTES)
        .and_then(|_| fs::read_to_string(path).ok())
        .map(Some)
        .ok_or_else(|| {
            let name = path.file_name().unwrap_or_default().display();
            format!("無法讀取 {name}，請存成 UTF-8，大小不超過 64 KB")
        })
}

fn is_color(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
}

impl Manifest {
    /// Themes come from other people, so nothing in them is taken on trust.
    fn check(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
            return Err(format!("名稱需要 1 到 {MAX_NAME_CHARS} 個字"));
        }
        if self.voice.chars().count() > MAX_VOICE_CHARS {
            return Err(format!("聲音最多 {MAX_VOICE_CHARS} 個字"));
        }
        if self.appearance.chars().count() > MAX_APPEARANCE_CHARS {
            return Err(format!("外觀最多 {MAX_APPEARANCE_CHARS} 個字"));
        }
        for palette in [&self.colors.light, &self.colors.dark] {
            for color in [&palette.accent, &palette.ground, &palette.ink] {
                if !is_color(color) {
                    return Err(format!("顏色「{color}」不正確，格式為 #ffd84d"));
                }
            }
        }
        self.avatar.as_ref().map_or(Ok(()), Avatar::check)
    }
}

impl Avatar {
    /// A custom theme may have a different frame size or only some actions.
    /// Keep its own names and timing, but never play outside the actual image.
    fn fit(&mut self, width: u32, height: u32) -> Result<(), String> {
        let columns = width / self.frame.width;
        let rows = height / self.frame.height;
        self.actions
            .retain(|_, action| action.frames <= columns && action.row < rows);
        if !self.actions.contains_key("idle") {
            return Err("角色圖缺少待機動作".into());
        }
        Ok(())
    }

    fn check(&self) -> Result<(), String> {
        let side = 1..=MAX_SIDE;
        let fits = side.contains(&self.frame.width) && side.contains(&self.frame.height);
        let is_plain = |name: &str| !name.starts_with('.') && !name.contains(['/', '\\', ':']);
        let moves = self.actions.values().all(|action| {
            (1..=MAX_FRAMES).contains(&action.frames)
                && action.row < MAX_FRAMES
                && (0.1..=60.0).contains(&action.fps)
        });
        if fits && moves && is_plain(&self.image) && self.actions.contains_key("idle") {
            Ok(())
        } else {
            Err("theme.json 的角色設定不正確".into())
        }
    }
}

impl Themes {
    pub fn new(data_dir: &std::path::Path) -> Self {
        Self {
            folder: data_dir.join(FOLDER),
        }
    }

    fn path(&self, id: &str) -> Result<PathBuf, String> {
        if id.is_empty() || id.starts_with('.') || id.contains(['/', '\\', ':']) {
            return Err("沒有這個主題".into());
        }
        Ok(self.folder.join(id))
    }

    fn manifest(&self, id: &str) -> Result<Manifest, String> {
        if id == CLASSIC {
            return Ok(serde_json::from_str(CLASSIC_THEME).expect("checked by a test"));
        }
        if id == BUILT_IN {
            return Ok(built_in_manifest());
        }
        if let Some(form) = companion(id) {
            let mut manifest = built_in_manifest();
            manifest.name = form.name.into();
            manifest.appearance = form.appearance.into();
            manifest.colors.light.accent = form.accent.into();
            manifest.colors.dark.accent = form.accent.into();
            return Ok(manifest);
        }
        let text = read_text(&self.path(id)?.join(MANIFEST))?.ok_or("沒有這個主題")?;
        let manifest: Manifest =
            serde_json::from_str(&text).map_err(|error| format!("theme.json：{error}"))?;
        manifest.check()?;
        Ok(manifest)
    }

    pub fn get(&self, id: &str) -> Result<Theme, String> {
        let manifest = self.manifest(id)?;
        let built_in = is_builtin(id);
        let folder = self.path(id)?;
        let read = |name: &str| match built_in {
            true => Ok(None),
            false => read_text(&folder.join(name)),
        };
        let template = read(PROMPT)?.unwrap_or_else(|| DEFAULT_PROMPT.to_owned());
        Ok(Theme {
            id: id.to_owned(),
            built_in,
            personality: read(PERSONALITY)?,
            avatar_prompt: template.replacen(APPEARANCE_MARK, manifest.appearance.trim(), 1),
            manifest,
        })
    }

    /// The built-in one first, the rest by name. Broken ones are left out.
    pub fn list(&self) -> Vec<Theme> {
        let mut own: Vec<_> = fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|id| !is_builtin(id) && !id.starts_with('.'))
            .filter_map(|id| {
                self.get(&id)
                    .inspect_err(|problem| tracing::warn!(%id, %problem, "skipped a theme"))
                    .ok()
            })
            .collect();
        own.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
        builtin_ids()
            .filter_map(|id| self.get(id).ok())
            .chain(own)
            .collect()
    }

    /// The character, and the picture its frames are cut from.
    pub fn avatar(&self, id: &str) -> Result<(Avatar, Vec<u8>), String> {
        let Some(mut avatar) = self.manifest(id)?.avatar else {
            let avatar = built_in_manifest().avatar.ok_or("沒有角色圖")?;
            return Ok((avatar, LOKI_SHEET.to_vec()));
        };
        let bundled = match id {
            BUILT_IN => Some(LOKI_SHEET),
            CLASSIC => Some(CLASSIC_SHEET),
            _ => companion(id).map(|form| form.sheet),
        };
        if let Some(sheet) = bundled {
            return Ok((avatar, sheet.to_vec()));
        }
        let path = self.path(id)?.join(&avatar.image);
        let size = plain_size(&path).ok_or("找不到角色圖")?;
        if size > MAX_IMAGE_BYTES {
            return Err("角色圖超過 12 MB".into());
        }
        let bytes = fs::read(&path).map_err(|error| format!("讀不到角色圖：{error}"))?;
        let (width, height) = dimensions(&bytes)?;
        avatar.fit(width, height)?;
        Ok((avatar, bytes))
    }

    /// Where the host finds this theme's personality, if it has its own.
    pub fn personality_file(&self, id: &str) -> Option<PathBuf> {
        let path = self.path(id).ok()?.join(PERSONALITY);
        (!is_builtin(id) && matches!(read_text(&path), Ok(Some(_)))).then_some(path)
    }

    pub fn save(&self, draft: Draft) -> Result<Theme, String> {
        let id = match draft.id {
            Some(id) if is_builtin(&id) => return Err("內建主題不能修改".into()),
            Some(id) => id,
            None => Uuid::new_v4().simple().to_string()[..8].to_owned(),
        };
        let folder = self.path(&id)?;
        let manifest = Manifest {
            name: draft.name.trim().to_owned(),
            appearance: draft.appearance.trim().to_owned(),
            voice: draft.voice.trim().to_owned(),
            colors: draft.colors,
            avatar: self.manifest(&id).ok().and_then(|known| known.avatar),
        };
        manifest.check()?;
        fs::create_dir_all(&folder).map_err(|error| unsaved(&error))?;
        self.write(&id, &manifest)?;
        let personality = folder.join(PERSONALITY);
        read_text(&personality)?;
        let written = match draft.personality.trim() {
            "" if personality.exists() => fs::remove_file(&personality),
            "" => Ok(()),
            text => fs::write(&personality, format!("{text}\n")),
        };
        written.map_err(|error| unsaved(&error))?;
        self.get(&id)
    }

    fn write(&self, id: &str, manifest: &Manifest) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(manifest).map_err(|error| error.to_string())?;
        let path = self.path(id)?.join(MANIFEST);
        let draft = path.with_extension("new");
        fs::write(&draft, json)
            .and_then(|()| fs::rename(&draft, &path))
            .map_err(|error| unsaved(&error))
    }

    /// Cuts up a picture made with the prompt and gives it to the theme.
    pub fn import_sheet(&self, id: &str, picture: &[u8]) -> Result<Theme, String> {
        if is_builtin(id) {
            return Err("內建主題不能修改".into());
        }
        self.manifest(id)?;
        self.give_sheet(id, &cut_sheet(picture)?)
    }

    fn give_sheet(&self, id: &str, png: &[u8]) -> Result<Theme, String> {
        let manifest = self.manifest(id)?;
        let timing = sheet_timing(png)?;
        fs::write(self.path(id)?.join(&timing.image), png).map_err(|error| unsaved(&error))?;
        self.make_icon(id, &timing, png)?;
        let avatar = Some(timing);
        self.write(id, &Manifest { avatar, ..manifest })?;
        self.get(id)
    }

    /// A new theme like `base`, with another name and a character cut before.
    pub fn with_character(
        &self,
        base: Theme,
        name: String,
        appearance: String,
        sheet: &[u8],
    ) -> Result<Theme, String> {
        let made = self.save(Draft {
            id: None,
            name,
            appearance,
            voice: base.manifest.voice,
            personality: base.personality.unwrap_or_default(),
            colors: base.manifest.colors,
        })?;
        self.give_sheet(&made.id, sheet).inspect_err(|_| {
            // Half a theme is of no use to anybody.
            if let Err(problem) = self.delete(&made.id) {
                tracing::warn!(%problem, "an unfinished theme stayed");
            }
        })
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        // Only a folder that really is a theme.
        if is_builtin(id) {
            return Err("內建主題不能刪除".into());
        }
        let folder = self.path(id)?;
        if !folder.join(MANIFEST).is_file() {
            return Err("沒有這個主題".into());
        }
        fs::remove_dir_all(folder).map_err(|error| format!("無法刪除主題：{error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTIONS: [&str; 16] = [
        "idle",
        "thinking",
        "talking",
        "working",
        "asking",
        "happy",
        "sad",
        "walk",
        "tool",
        "listening",
        "mischievous",
        "amused",
        "annoyed",
        "confused",
        "worried",
        "tired",
    ];

    fn draft(id: Option<&str>, name: &str) -> Draft {
        Draft {
            id: id.map(str::to_owned),
            name: name.into(),
            appearance: "a tin robot".into(),
            voice: "a tin voice".into(),
            personality: "Your name is Bolt.".into(),
            colors: built_in_manifest().colors,
        }
    }

    #[test]
    fn prompt_pairs_match_all_built_in_atlases() {
        let prompt = drawing_prompt("  一隻松鼠  ").unwrap();
        assert!(prompt.contains("Character: 一隻松鼠."));
        assert!(prompt.contains("8 columns and 8 rows"));
        assert!(prompt.contains("2048x2048"));
        assert!(prompt.contains("walk, face RIGHT"));
        assert!(prompt.contains("tool, type on a tiny laptop"));
        let lines: Vec<_> = prompt
            .lines()
            .filter(|line| line.starts_with("Row "))
            .collect();
        assert_eq!(lines.len(), 8);
        for (index, pair) in ACTIONS.chunks_exact(2).enumerate() {
            let (left, right) = lines[index].split_once(" Right ").unwrap();
            assert!(left.starts_with(&format!("Row {} — Left {},", index + 1, pair[0])));
            assert!(right.starts_with(&format!("{},", pair[1])));
        }

        let folder = tempfile::tempdir().unwrap();
        let themes = Themes::new(folder.path());
        for id in builtin_ids() {
            let (avatar, png) = themes.avatar(id).unwrap();
            assert_eq!(avatar.image, "sheet-complete.png");
            assert_eq!(avatar.frame.width, sheet::WIDTH);
            assert_eq!(avatar.frame.height, sheet::HEIGHT);
            assert_eq!(
                dimensions(&png).unwrap(),
                (sheet::WIDTH * sheet::COLUMNS, sheet::HEIGHT * sheet::ROWS)
            );
            assert_eq!(avatar.actions.len(), ACTIONS.len());
            for (row, name) in ACTIONS.iter().enumerate() {
                let action = avatar.actions[*name];
                assert_eq!((action.row, action.frames), (row as u32, 4), "{id} {name}");
            }
        }
    }

    #[test]
    fn a_new_drawing_cannot_silently_drop_nine_actions() {
        let raw = sample_picture(4, 7, None);
        assert!(cut_generated_sheet(&raw).unwrap_err().contains("8 欄 8 排"));
    }

    #[test]
    fn imports_and_drafts_follow_the_image_even_with_an_old_prompt() {
        let folder = tempfile::tempdir().unwrap();
        let themes = Themes::new(folder.path());
        let made = themes.save(draft(None, "Bolt")).unwrap();
        let path = themes.path(&made.id).unwrap();
        fs::write(
            path.join(PROMPT),
            "4 columns and 7 rows. Character: {appearance}.",
        )
        .unwrap();
        let built_in = built_in_manifest().avatar.unwrap();

        for (columns, rows, actions) in [(4, 7, 7), (8, 8, 16)] {
            let raw = sample_picture(columns, rows, None);
            let imported = themes.import_sheet(&made.id, &raw).unwrap();
            assert_eq!(
                imported.avatar_prompt,
                "4 columns and 7 rows. Character: a tin robot."
            );
            let (avatar, png) = themes.avatar(&made.id).unwrap();
            assert_eq!(avatar.image, "sheet.png");
            assert_eq!(imported.manifest.avatar.as_ref(), Some(&avatar));
            assert_eq!(dimensions(&png).unwrap(), (1536, 410 * actions as u32));
            assert_eq!(avatar, sheet_timing(&png).unwrap());
            assert_eq!(avatar.actions.len(), actions);
            for &name in &ACTIONS[..actions] {
                assert_eq!(avatar.actions[name], built_in.actions[name]);
            }
            let copy = themes
                .with_character(imported, "Nut".into(), "一隻松鼠".into(), &png)
                .unwrap();
            assert_eq!(copy.manifest.avatar.as_ref(), Some(&avatar));
            assert!(themes.give_sheet(&made.id, &raw).is_err());
            assert_eq!(themes.avatar(&made.id).unwrap(), (avatar, png));
        }
    }

    #[test]
    fn loading_a_custom_atlas_keeps_its_own_timing_and_skips_missing_rows() {
        let folder = tempfile::tempdir().unwrap();
        let themes = Themes::new(folder.path());
        let made = themes.save(draft(None, "Bolt")).unwrap();
        let mut avatar = built_in_manifest().avatar.unwrap();
        avatar.image = "custom.png".into();
        avatar.frame = Frame {
            width: 48,
            height: 48,
        };
        let wave = Action {
            row: 1,
            frames: 2,
            fps: 3.5,
            repeats: false,
        };
        avatar.actions.insert("wave".into(), wave);
        let path = themes.path(&made.id).unwrap().join(&avatar.image);
        fs::write(path, sample_picture(4, 7, None)).unwrap();
        let manifest = Manifest {
            avatar: Some(avatar),
            ..made.manifest
        };
        themes.write(&made.id, &manifest).unwrap();
        let (loaded, _) = themes.avatar(&made.id).unwrap();
        assert_eq!(loaded.actions["wave"], wave);
        assert_eq!(loaded.actions.len(), 8);
        assert!(!loaded.actions.contains_key("walk"));
    }

    #[test]
    fn the_built_in_theme_is_sound_and_cannot_be_changed() {
        let folder = tempfile::tempdir().unwrap();
        let themes = Themes::new(folder.path());
        built_in_manifest().check().unwrap();
        let theme = themes.get(BUILT_IN).unwrap();
        assert!(theme.avatar_prompt.contains("cyber fox"));
        assert!(!theme.avatar_prompt.contains(APPEARANCE_MARK));
        assert!(themes.save(draft(Some(BUILT_IN), "x")).is_err());
        assert!(themes.delete(BUILT_IN).is_err());
    }

    #[test]
    fn classic_is_selectable_but_the_fox_stays_first() {
        let folder = tempfile::tempdir().unwrap();
        let themes = Themes::new(folder.path());
        assert_eq!(themes.list()[0].id, BUILT_IN);
        let classic = themes.get(CLASSIC).unwrap();
        assert!(classic.built_in);
        assert!(classic.avatar_prompt.contains("trickster imp"));
        classic.manifest.check().unwrap();
        assert_eq!(themes.avatar(CLASSIC).unwrap().1, CLASSIC_SHEET);
        assert!(themes.delete(CLASSIC).is_err());
        assert!(themes.save(draft(Some(CLASSIC), "x")).is_err());
        assert!(themes.import_sheet(CLASSIC, LOKI_SHEET).is_err());
    }

    #[test]
    fn companions_are_persistent_read_only_choices_with_independent_art() {
        let folder = tempfile::tempdir().unwrap();
        let themes = Themes::new(folder.path());
        let listed = themes.list();
        assert_eq!(
            listed
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            [
                "loki",
                "loki-classic",
                "frostey-rabbit",
                "loki-night-owl",
                "loki-frostfire"
            ]
        );
        for form in COMPANIONS {
            let selected = themes.get(form.id).unwrap();
            assert!(selected.built_in && selected.personality.is_none());
            assert_eq!(selected.manifest.name, form.name);
            assert!(!selected.avatar_prompt.contains("cyber fox"));
            selected.manifest.check().unwrap();
            assert!(themes.save(draft(Some(form.id), "changed")).is_err());
            assert!(themes.import_sheet(form.id, LOKI_SHEET).is_err());
            assert!(themes.delete(form.id).is_err());
            let reloaded = Themes::new(folder.path());
            let (_, bytes) = reloaded.avatar(form.id).unwrap();
            assert!(bytes == form.sheet && bytes != LOKI_SHEET);
            assert!(bytes.len() as u64 <= MAX_IMAGE_BYTES);
        }
    }

    #[test]
    fn a_theme_is_made_changed_shown_and_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let themes = Themes::new(folder.path());
        let made = themes.save(draft(None, " Bolt ")).unwrap();
        assert_eq!(made.manifest.name, "Bolt");
        assert!(made.avatar_prompt.contains("Character: a tin robot."));
        assert!(themes.personality_file(&made.id).is_some());
        assert_eq!(
            themes.avatar(&made.id).unwrap().1,
            LOKI_SHEET,
            "until it has its own"
        );

        let plain = Draft {
            personality: String::new(),
            ..draft(Some(&made.id), "Nut")
        };
        themes.save(plain).unwrap();
        assert!(themes.personality_file(&made.id).is_none());
        assert_eq!(themes.list().len(), builtin_ids().count() + 1);
        themes.delete(&made.id).unwrap();
        assert_eq!(themes.list().len(), builtin_ids().count());
    }

    #[test]
    fn a_personality_that_cannot_be_read_is_never_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let themes = Themes::new(folder.path());
        let made = themes.save(draft(None, "Bolt")).unwrap();
        let file = themes.path(&made.id).unwrap().join(PERSONALITY);
        fs::write(&file, [0xff, 0xfe, 0x60, 0x4f]).unwrap();
        assert!(themes.personality_file(&made.id).is_none());
        assert!(themes.get(&made.id).unwrap_err().contains("UTF-8"));
        assert!(themes.save(draft(Some(&made.id), "Nut")).is_err());
        assert_eq!(fs::read(&file).unwrap().len(), 4);

        #[cfg(unix)]
        {
            let secret = folder.path().join(".env");
            fs::write(&secret, "KEY=1").unwrap();
            fs::remove_file(&file).unwrap();
            std::os::unix::fs::symlink(&secret, &file).unwrap();
            assert!(themes.personality_file(&made.id).is_none());
        }
    }

    #[test]
    fn a_theme_from_someone_else_cannot_reach_outside_its_folder() {
        let folder = tempfile::tempdir().unwrap();
        let themes = Themes::new(folder.path());
        let made = themes.save(draft(None, "Bolt")).unwrap();
        for id in ["..", "../x", "", "a/b", "C:x"] {
            assert!(
                themes.get(id).is_err() && themes.delete(id).is_err(),
                "{id}"
            );
        }
        let bad = |edit: fn(&mut Manifest)| {
            let mut manifest = built_in_manifest();
            edit(&mut manifest);
            themes.write(&made.id, &manifest).unwrap();
            themes.get(&made.id).is_err()
        };
        assert!(bad(
            |m| m.avatar.as_mut().unwrap().image = "../../secret.png".into()
        ));
        assert!(bad(|m| m.colors.dark.ink = "red;}body{".into()));
        assert!(bad(|m| m.avatar.as_mut().unwrap().frame.width = 0));
        assert_eq!(
            themes.list().len(),
            builtin_ids().count(),
            "broken themes are left out"
        );
    }
}
