# 變幻莫測的動作圖集

自 0.3.25 起可在「設定 → 主題」直接選擇下方任一造型作為日常角色。變身只在桌面暫時顯示，OBS 使用日常角色。

從本機開啟 [動作預覽](form-preview.html)，可同步播放三款造型、逐幀查看，或切換淺色背景。預覽只讀取這份專案的 PNG，無須啟動桌面程式。頁面循環播放每個動作，桌寵在日常使用時依情境選擇動作。

| 造型 | 完整圖集 | 外觀來源 |
| --- | --- | --- |
| 冰霜月兔 | [rabbit-sheet.png](../apps/desktop/src/avatar/forms/rabbit-sheet.png) | 僅使用 Frostey 的原畫 `Frostey-Character.png`。設定頁縮圖取自第 11 列第 4 幀 |
| 夜巡鴞 | [owl-sheet.png](../apps/desktop/src/avatar/forms/owl-sheet.png) | [夜巡鴞原畫](../apps/desktop/src/avatar/forms/owl.png) |
| 霜焰幼龍 | [dragon-sheet.png](../apps/desktop/src/avatar/forms/dragon-sheet.png) | [霜焰幼龍原畫](../apps/desktop/src/avatar/forms/dragon.png) |

## 版面與動作

每款由四張 4 × 4 透明分圖組成。依人物輪廓取出完整的幀，保留原始像素和跳躍離地的高度，將站姿對齊腳底。每格 384 × 410 像素，四欄十六列，共 1536 × 6560 像素。速度和循環方式沿用[內建主題的動作定義](../apps/desktop/src-tauri/themes/loki/theme.json)。

| 圖集列號 | 從上到下的動作 |
| --- | --- |
| 1–4 | 待機、思考、說話、工作 |
| 5–8 | 提問、開心、難過、向右走 |
| 9–12 | 使用工具、聆聽、嘲諷、偷笑 |
| 13–16 | 不耐煩、疑惑、擔心、疲倦 |

## 生成提示詞

使用內建 `image_gen`，設定 `transparent_background=true`。每次只附該款角色的一張參考圖。將下方範本的 `{character}` 替換成對應的角色段落，`{actions}` 替換成一組動作。每款各生成四次。

```text
Edit the reference character into ONE production 2D transparent animation sprite sheet, square 1:1 PNG. Strict regular FOUR COLUMNS by FOUR ROWS, 16 separate full body drawings in total. Each ROW is a 4-frame animation, from left to right. The original character must stay recognizable at small sizes. Distinct redrawn poses and expressions, never identical clones. The only reference for this sheet is the provided picture.

{character}

Mandatory geometry: an invisible 4 by 4 equal grid. One single full figure in each cell with a clear transparent gap on every side including above the ears and below the feet. Centre each figure at 12.5%,37.5%,62.5%,87.5% across and down the sheet. Keep each figure within 80% of its cell. Same camera size across all 16 frames, consistent foot baseline across each row. Full body including all hair, ears, limbs, tails, clothes, accessories, feet and any props, NO cropping or overlap. Always face viewer unless the action explicitly calls for profile. Show four distinct successive phases, progressing left to right on each line.

{actions}

Use pure transparent empty background with alpha across the entire page. No text at all, no lettering, numbers, lines, frames, symbols, sparkles, icons, detached elements, motion lines, ground, floor or shadows. Tools must touch the figure. Each sprite an isolated silhouette. Four rows and exactly four individual sprites per row.
```

### 冰霜月兔

```text
One human anime rabbit girl, EXACTLY the supplied Frostey character including long wavy blush-white pink hair, white fluffy lop rabbit ears that hang out to both sides, red eyes with wine lashes, twin sapphire blue roses with ribbon on viewer's left next to her bangs, rich navy blue frilly dress with blue bows and white sleeves, opaque white stockings, dark Mary Jane shoes. Same gentle pink and cool purple cel shading, delicate soft thin lilac line art, adorable full-body chibi anime miniatures, large head and short legs. Keep entire skirt modest, legs together when standing, feet visible. All ages, wholesome, fully dressed. She is a human bunny girl throughout. Keep her original teasing, sly beauty. No horns, no black or gold accents, no crescent or collar, no animal muzzle, no fox or tail, no sticker rim.
```

### 夜巡鴞

```text
Exactly the round, chubby ink-purple OWL in the input, white heart-shaped cheek disks, tiny golden curved horns, huge amber eyes, tiny hooked gold beak, cyan feather tufts, crescent pendant, cyan wing tips, tiny gold talons, white thin die cut keyline, bold smooth near-black contours, clean crisp cel-shaded art. Wings serve as expressive hands, use wing tips for gestures and tools. Never add arms, human hands or a tail.
```

### 霜焰幼龍

```text
Exactly the plump ink-purple baby DRAGON in the input, two curved yellow horns, amber eyes, white muzzle with two nostrils and a single little fang, segmented pale belly, golden crescent, short paws, little cyan bat wings separate from forearms and cyan flame tail. Consistent thin white die cut keyline, bold smooth nearly black contours, clean crisp cel-shaded art. Keep tail curled close and wings compact so they never touch the next dragon.
```

### 第 1 至 4 列

```text
Row 1 (4 drawings): Idle. Rest with relaxed arms lowered, eyes open; inhale and lift shoulders; blink both eyes closed; exhale and reopen eyes.
Row 2 (4 drawings): Thinking. Look up, raise a hand toward chin, rest hand on chin while tilting head, ponder while turning gaze to the other side.
Row 3 (4 drawings): Talking to the viewer. Mouth small and closed, mouth small round o, mouth wide open smiling, mouth half open. Move hands expressively in sync.
Row 4 (4 drawings): Working. Hold a single clearly visible silver spanner wrench in every frame, rotate it upright, sideways, down, upright again. No other equipment.
```

### 第 5 至 8 列

```text
Row 1 (4 drawings): Asking for attention. Raise a hand, wave left, wave right, lower halfway, curious eyes.
Row 2 (4 drawings): Happy. Grin, bend knees briefly, jump up joyfully with both arms lifted, land with a bright closed-eye smile.
Row 3 (4 drawings): Sad. Lose smile, shoulders slump, look down sadly, lift hand to wipe one small tear.
Row 4 (4 drawings): Walk cycle. STRICTLY RIGHT-facing side profile in ALL FOUR frames, motion in place to the RIGHT. Lead with one foot, passing stance, lead with opposite foot, follow through. Sideways profile, nose points to viewer's right.
```

### 第 9 至 12 列

```text
Row 1 (4 drawings): Using tool. Look at a little open slate-gray laptop in front, tapping with alternate hands, lean forward and focus, look up. Always both hands behind the laptop keyboard, laptop screen faces character. No logos.
Row 2 (4 drawings): Listening. Raise a hand to the side of the head, cup it to hear better, lean toward viewer, nod. No props.
Row 3 (4 drawings): Playful taunt. Chin propped on one hand, half-lidded sly sideways look, raise one eyebrow with teasing smirk, wink with cheeky little tongue out.
Row 4 (4 drawings): Amused. Slowly break into a laugh, cover mouth with one hand, eyes close laughing, giggle with shoulders up and both eyes closed.
```

### 第 13 至 16 列

```text
Row 1 (4 drawings): Annoyed. Frown, cross arms, pout with one foot lifted, tap foot down staring sideways with arms folded.
Row 2 (4 drawings): Confused. Head tilts strongly to the left with wide eyes, then center, strongly to the right, shrug both palms up.
Row 3 (4 drawings): Worried. Nervously clasp hands close to chest, glance right, glance left, anxious expression and hunched shoulders.
Row 4 (4 drawings): Tired. Eyelids droop, yawn with hand over mouth, eyes shut, head bowed asleep on feet. No bed, no objects.
```
