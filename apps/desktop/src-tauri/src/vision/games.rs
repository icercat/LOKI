//! Narrow labels for a small, local vision model. The second pass checks the
//! event independently before it can become a spoken line.
type Event = (&'static str, &'static str, &'static str);

// These labels are also checked by a separate yes/no pass. Avoid treating a
// banner portrait, an inventory grid or combat effects as newly acquired items.
const BANNER: Event = (
    "pull banner with 1/10 pull buttons or a currency confirmation dialog, no results",
    "還在看池子，先看清楚是哪一池。",
    "我在旁邊看，你慢慢選。",
);
const REVEAL: Event = (
    "one newly acquired pull item with name and stars on a reveal screen",
    "單張結果出來了，看看這張！",
    "揭曉了，這張是你在等的嗎？",
);
const SUMMARY: Event = (
    "multi-pull results with several separate reward cards and rarity stars",
    "整排結果出來了，先看高星的那幾張。",
    "這排裡面，你最喜歡哪一張？",
);

const QUEST: Event = (
    "a quest dialogue changes with a legible speaker name, objective or location",
    "這段對話有線索耶，先聽聽看。",
    "這句話好像值得多看一眼。",
);

pub(super) fn vocabulary(id: &str) -> Option<(&'static str, &'static [Event])> {
    let result: (&str, &[Event]) = match id {
        "mc" => (
            "Minecraft",
            &[
                (
                    "chest or container inventory grid opens",
                    "這箱子一開，你又要開始整理人生了。",
                    "先說好，背包滿了別看我。",
                ),
                (
                    "an explosion with obvious smoke particles",
                    "這個爆破拆遷隊，收費幾顆火藥？",
                    "你這樣挖礦，鄰居知道嗎？",
                ),
                (
                    "a very high view looking down over the terrain",
                    "站這麼高，水桶在哪一格？",
                    "這個高度，我先替你捏一把汗。",
                ),
                (
                    "player riding or next to a horse",
                    "馬都準備好了，你還在想路線喔？",
                    "這匹馬看起來比你還有方向感。",
                ),
                (
                    "blocks being placed to build a structure",
                    "這棟蓋完要不要收門票？",
                    "你負責蓋，我負責找哪裡歪。",
                ),
                (
                    "blocks breaking as the player mines",
                    "你這一鎬，有挖到下班時間嗎？",
                    "挖到鑽石記得分我一顆。",
                ),
                (
                    "death screen showing You Died or Respawn",
                    "重生按鈕都快認識你了。",
                    "先記座標，吐槽可以等一下。",
                ),
            ],
        ),
        "apex" => (
            "Apex Legends",
            &[
                (
                    "a loot panel opens with item names and rows",
                    "慢慢挑，你是來逛百貨的嗎？",
                    "戰利品可以看，後面也記得看。",
                ),
                (
                    "a bright yellow vertical zipline close to the camera",
                    "這條繩子上去，有人幫你按電梯嗎？",
                    "這條繩子，單程還是來回？",
                ),
                (
                    "pointing up at open sky near the end",
                    "你在找空投，還是看天氣？",
                    "這片天好看，地上也看一下。",
                ),
                (
                    "downed player: low viewpoint and red knocked HUD",
                    "這個貼地視角，風景如何？",
                    "地板涼嗎？先找個掩體。",
                ),
                (
                    "actively firing with a visible muzzle flash",
                    "這槍聲，隔壁隊都要來湊熱鬧了。",
                    "開火這麼熱鬧，小心有人繞後面。",
                ),
                (
                    "a large champion victory banner",
                    "這把可以吹到明天了。",
                    "冠軍到手，這段你有錄吧？",
                ),
            ],
        ),
        "d2" => (
            "Destiny 2",
            &[
                (
                    "a sparrow or vehicle tilting or rolling on its side",
                    "你騎的是快雀，還是洗衣機？",
                    "守護者，駕照是高塔發的嗎？",
                ),
                (
                    "a death screen with visible GUARDIAN DOWN text",
                    "守護者倒下，機靈又得加班了。",
                    "機靈說，這班可沒加班費。",
                ),
                (
                    "a luminous translucent barricade in front of the character",
                    "躲得好，這面牆值得加薪。",
                    "這道屏障比我還會照顧你。",
                ),
                (
                    "aiming down a weapon sight or firing a gun",
                    "這準星一架，我都不敢呼吸了。",
                    "這把槍的聲勢我給滿分。",
                ),
                (
                    "opening the gear inventory with equipment icons",
                    "配裝五分鐘，打怪兩秒鐘？",
                    "又在幫守護者挑衣服啦？",
                ),
                (
                    "large bright super attack cast by the player",
                    "這個光害，高塔看得見嗎？",
                    "你這招亮得我想戴墨鏡。",
                ),
            ],
        ),
        "genshin" => (
            "Genshin Impact",
            &[
                SUMMARY,
                REVEAL,
                BANNER,
                QUEST,
                (
                    "a Wish animation with a meteor trail in a swirling sky before the reveal",
                    "流星來了，等它落地再揭曉。",
                    "這顆流星讓我也跟著緊張了。",
                ),
                (
                    "a character gliding with wings open",
                    "風之翼都打開了，空中視野真好。",
                    "這段路用飛的，派蒙應該很熟。",
                ),
                (
                    "a chest lid opens and loot appears",
                    "寶箱開了，看看裡面有什麼。",
                    "旅行者又多了一筆旅費。",
                ),
                (
                    "the word Vaporize or 蒸發 over an enemy in battle",
                    "這下蒸發，水火配合得真好。",
                    "這鍋開了，蒸氣都冒出來了。",
                ),
            ],
        ),
        "hsr" => (
            "崩壞：星穹鐵道",
            &[
                SUMMARY,
                REVEAL,
                BANNER,
                QUEST,
                (
                    "a Warp ticket entering the slot or the Warp Express door opening in the pull animation",
                    "車門要開了，等結果亮出來。",
                    "帕姆，這次載了什麼來？",
                ),
                (
                    "a character shoots at an enemy from a distance",
                    "這個距離出手，挺會挑位置喔。",
                    "這一發，對面可得接好了。",
                ),
                (
                    "a character strikes the enemy at close range",
                    "貼這麼近，開拓者是要收過路費嗎？",
                    "離這麼近，這下夠有誠意。",
                ),
                (
                    "a dark swirling transition into combat",
                    "這一轉，又要開始算戰技點了。",
                    "打起來了，戰技點留一個給補師。",
                ),
                (
                    "the world map closes and the party is outdoors",
                    "地圖都收了，這次認得路吧？",
                    "路線看好了嗎？別又繞一圈。",
                ),
                (
                    "a full screen illustrated ultimate cut-in",
                    "這個終結技，排場我先給滿分。",
                    "這招帥歸帥，下一輪怎麼辦？",
                ),
                (
                    "a battle victory or rewards screen",
                    "獎勵到手，該不會又要再來一次吧？",
                    "打完收工，還是再刷一場？",
                ),
            ],
        ),
        _ => return None,
    };
    Some(result)
}

pub(super) fn is_quest(event: &str) -> bool {
    event == QUEST.0
}

pub(super) fn is_preview(event: &str) -> bool {
    event == BANNER.0
}

pub(super) fn is_reward(event: &str) -> bool {
    event == REVEAL.0 || event == SUMMARY.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_games_separate_previews_from_single_and_batch_results() {
        for id in ["hsr", "genshin"] {
            let (_, events) = vocabulary(id).unwrap();
            assert_eq!(events.iter().filter(|event| is_reward(event.0)).count(), 2);
            assert_eq!(events.iter().filter(|event| is_preview(event.0)).count(), 1);
            assert!(!is_reward(BANNER.0));
            assert!(events.len() < 23, "X is reserved for no event");
        }
    }
}
