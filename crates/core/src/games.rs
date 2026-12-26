//! Only built-in notes enter the prompt. A client supplies a short game ID.

struct Game {
    id: &'static str,
    names: &'static [&'static str],
    notes: &'static str,
}

const GAMES: &[Game] = &[
    Game {
        id: "hsr",
        names: &[
            "星穹鐵道",
            "星穹铁道",
            "星鐵",
            "星铁",
            "star rail",
            "二相樂園",
            "二相乐园",
            "點星船",
            "虛照",
            "卡芙卡",
            "貝洛伯格",
            "匹諾康尼",
            "角色活動躍遷",
            "星軌專票",
            "星軌通票",
            "千星城",
            "異容所",
            "憶泡電影院",
            "星穹列車",
            "來自膠卷的旅客",
            "米哈伊爾",
        ],
        notes: include_str!("games/star-rail.md"),
    },
    Game {
        id: "genshin",
        names: &[
            "原神",
            "genshin",
            "提瓦特",
            "至冬堡",
            "至冬宮",
            "派蒙",
            "槲寄生計畫",
            "至冬女皇",
            "聖土化",
            "至冬篇",
            "蒙德",
            "楓丹",
            "曙光車站",
            "彩冰鎮",
            "至冬城",
            "致無垢的黎明",
            "她所眷愛的世界",
            "嚴冬計畫",
            "呼嘯社",
            "糾纏之緣",
            "相遇之緣",
        ],
        notes: include_str!("games/genshin-impact.md"),
    },
];

const CURRENT: &str = "## 近期主線";
const DRAWS: &str = "## 抽卡辨識";

const PORTRAITS: &str = include_str!("games/star-rail-portraits.md");
const CHECK_PORTRAIT: &str = "《星穹鐵道》外觀線索只涵蓋少數預設造型。先讀同一格的名稱與分類，文字清楚時以結果為準。名字被裁掉時，至少核對髮型、配件等兩種特徵，才說『看起來像』。只有髮色或線索互相衝突就省略名字。抽卡只看最後畫面的結果格，先排除光錐插畫、服裝、卡池預覽和隊友。對話框的人名只代表說話者。";

fn portraits() -> impl Iterator<Item = (&'static str, &'static str)> {
    PORTRAITS
        .split_once("## 資料來源")
        .map_or(PORTRAITS, |(notes, _)| notes)
        .split("\n### ")
        .skip(1)
        .filter_map(|s| s.trim().split_once('\n'))
}

/// Share the compact descriptions between the desktop and server vision paths.
pub fn append_portraits(prompt: &mut String, id: &str) {
    if id == "hsr" {
        prompt.push('\n');
        prompt.push_str(CHECK_PORTRAIT);
        for (aliases, body) in portraits() {
            prompt.push('\n');
            prompt.push_str(aliases.split('｜').next().unwrap_or(aliases));
            prompt.push('：');
            for line in body.lines() {
                prompt.push_str(line.split_once('：').map_or(line, |(_, details)| details));
            }
        }
        prompt.push('\n');
    }
}

impl Game {
    fn mentioned(&self, text: &str) -> bool {
        self.names.iter().any(|&name| text.contains(name))
            || (self.id == "hsr"
                && text
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|word| word == "hsr"))
    }
}

/// Short names like 阿哈 also occur in ordinary speech.
pub fn append_chat_portraits(prompt: &mut String, message: &str) {
    let text = message.to_ascii_lowercase();
    let rail = GAMES
        .iter()
        .any(|game| game.id == "hsr" && game.mentioned(&text));
    let appearance = ["外觀", "長相", "辨識", "認人", "髮型", "長怎樣", "長什麼樣"]
        .iter()
        .any(|&term| text.contains(term));
    let mut first = true;
    for (aliases, body) in portraits() {
        let named = aliases.split('｜').any(|alias| {
            if alias.is_ascii() {
                let english = alias.to_ascii_lowercase();
                return (rail || appearance) && text.contains(english.as_str());
            }
            let ambiguous = matches!(alias, "阿哈" | "真珠" | "鯊魚妹");
            (!ambiguous || rail || appearance || text == alias) && text.contains(alias)
        });
        if named || (rail && (appearance || text.contains("這是誰") || text.contains("抽到誰")))
        {
            if first {
                prompt.push_str("\n\n《崩壞：星穹鐵道》外觀參考。談論其他作品時略過。\n");
                prompt.push_str(CHECK_PORTRAIT);
                first = false;
            }
            prompt.push('\n');
            prompt.push_str(aliases);
            prompt.push('\n');
            prompt.push_str(body);
        }
    }
}

pub fn memory_notes(id: &str) -> Option<Vec<String>> {
    if id == "hsr-portraits" {
        let notes = portraits()
            .map(|(aliases, body)| {
                let name = aliases.split('｜').next().unwrap_or(aliases);
                let details = body
                    .lines()
                    .map(|line| line.trim_start_matches("- "))
                    .collect::<String>();
                format!("【星穹鐵道・角色外觀】{name}｜{details}")
            })
            .collect();
        return Some(notes);
    }
    Some(chapters(id)?.collect())
}

/// The same chapter paragraphs can be reviewed, recalled and removed individually.
pub fn chapters(id: &str) -> Option<impl Iterator<Item = String>> {
    let (_, recent) = screen_notes(id)?.split_once(CURRENT)?;
    let (quests, _) = recent.split_once(DRAWS)?;
    Some(
        quests
            .split("### ")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("【遊戲主線・BWIKI，2026-12-26】{}", s.replace('\n', "｜"))),
    )
}

pub fn draw_rules(id: &str) -> Option<&'static str> {
    let (_, rules) = screen_notes(id)?.split_once(DRAWS)?;
    Some(rules.trim())
}

pub const DRAW_GUIDE: &str = "抽卡時以最後一張為準，前兩張只用來確認過程。卡池宣傳圖、試用、背包、圖鑑與歷史紀錄都不是新獲得。卡池停留和歷史查詢給 0 分。只看到動畫時給 2 分，留待揭曉再慶祝。單件揭曉與整批結算優先給 9 到 10 分。以結果名稱、星數及分類為準，金光或紫光不代表指定角色。十連只計完整結算中不同的格子，同一格跨幀只算一次。若只看到單件，別把單件揭曉當作單抽。確認星級先數星標，底色只當輔助。完整結果恰有兩個五星格才說雙金。別把角色重複轉換的小圖當成第二份獎勵。看不清就只說能確認的類別。不要猜歪沒歪、保底、抽數、花費或鼓勵加抽。";

fn story(game: &Game) -> &'static str {
    game.notes
        .split_once("## 資料來源")
        .map_or(game.notes, |(body, _)| body.trim_end())
}

pub fn screen_notes(id: &str) -> Option<&'static str> {
    GAMES.iter().find(|game| game.id == id).map(story)
}

pub fn chat_notes(message: &str) -> impl Iterator<Item = &'static str> {
    let text = message.to_ascii_lowercase();
    GAMES
        .iter()
        .filter(move |game| game.mentioned(&text))
        .map(story)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_references_stay_in_their_game_and_keep_reveal_checks() {
        let cards = memory_notes("hsr-portraits").unwrap();
        assert_eq!(cards.len(), 5);
        let mut view = String::new();
        append_portraits(&mut view, "hsr");
        for card in cards {
            let name = card.split_once('】').unwrap().1.split('｜').next().unwrap();
            assert!(view.contains(name));
            assert!(card.contains("全身") && card.contains("光錐"));
            assert!(card.chars().count() <= 500 && !card.contains("https://"));
        }
        assert!(view.contains("雨天請勿排班") && view.contains("閃亮如她"));
        assert!(!view.contains("https://"));
        let mut chat = String::new();
        append_chat_portraits(&mut chat, "艾莲的頭髮是什麼顏色？");
        assert!(chat.contains("鯊魚尾巴") && !chat.contains("麥克風"));
        let mut all = String::new();
        append_chat_portraits(&mut all, "星鐵這是誰？");
        assert!(all.contains("真珠") && all.contains("知更鳥") && all.contains("耀嘉音"));
        let mut other = String::new();
        append_portraits(&mut other, "genshin");
        append_chat_portraits(&mut other, "阿哈哈哈，真珠耳環");
        assert!(other.is_empty());
    }

    #[test]
    fn only_matching_guides_are_included() {
        assert_eq!(chat_notes("星鐵跟原神有什麼差別？").count(), 2);
        assert_eq!(chat_notes("HSR").next(), screen_notes("hsr"));
        assert_eq!(chat_notes("今天想玩遊戲").count(), 0);
        assert_eq!(chat_notes("D2 槽").count(), 0);
        assert!(screen_notes("../other").is_none());
        assert!(chat_notes("千星城").next().unwrap().contains("4.8"));
        assert!(chat_notes("至冬堡").next().unwrap().contains("7.3"));
        assert!(chapters("unknown").is_none());
        assert!(draw_rules("d2").is_none());
        for game in GAMES {
            let notes = screen_notes(game.id).unwrap();
            let facts: Vec<_> = chapters(game.id).unwrap().collect();
            assert_eq!(facts.len(), 3);
            assert!(
                facts
                    .iter()
                    .all(|s| s.chars().count() <= 500 && !s.contains("抽卡辨識"))
            );
            assert!(draw_rules(game.id).unwrap().contains("抽卡"));
            assert!(notes.contains("故事起點") && !notes.contains("https://"));
        }
    }
}
