#!/usr/bin/env node
/**
 * node blood/verify/coverage.mjs [--details | --json] [--probe]
 *
 * Read-only inventory. --probe runs ONLY the synthetic tests below from a
 * disposable workspace using the locally installed, frozen Blood toolchain.
 * An observed scenario is never a claim about the entire operation, the wire,
 * durable storage, a device driver or UI integration.
 */
import { spawnSync } from 'node:child_process';
import { strict as assert } from 'node:assert';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const protocol = 'crates/protocol/src/message.rs';
const tauri = 'apps/desktop/src-tauri/src';
const text = path => readFileSync(join(root, path), 'utf8').replace(/\r\n?/g, '\n');
const lineAt = (s, pos) => s.slice(0, pos).split('\n').length;
const ref = (path, line) => `${path}#L${line}`;
const words = s => s.trim().split(/\s+/).filter(Boolean);

function* files(dir, accept) {
  for (const item of readdirSync(join(root, dir), { withFileTypes: true }).sort((a,b) => a.name.localeCompare(b.name))) {
    const path = `${dir}/${item.name}`;
    if (item.isDirectory()) yield* files(path, accept);
    else if (item.isFile() && accept.test(path)) yield path;
  }
}

// Preserve offsets for links; no searching generated bindings, tests, prose
// or a whole repository for an arbitrary protocol token.
function uncomment(source) {
  return source.replace(/r(#+)"[\s\S]*?"\1|"(?:\\.|[^"\\])*"|\/\/[^\n]*|\/\*[\s\S]*?\*\//g,
    part => part.startsWith('/') ? part.replace(/[^\n]/g, ' ') : part);
}

function requests(source) {
  const body = /pub\s+enum\s+ClientMessage\s*\{([\s\S]*?)^\}/m.exec(uncomment(source));
  assert(body, 'Missing ClientMessage');
  const offset = body.index + body[0].indexOf('{') + 1;
  const rows = [];
  for (const m of body[1].matchAll(/#\[serde\(\s*rename\s*=\s*"([^"]+)"\s*\)\]\s*(\w+)/g)) {
    rows.push({ name: m[1], variant: m[2], source: ref(protocol, lineAt(source, offset + m.index)) });
  }
  // Count variants separately so a new attribute or unrenamed variant cannot
  // silently shrink the denominator.
  const variants = [...body[1].matchAll(/^\s*([A-Z]\w*)\s*(?:\{|,|\()/gm)].map(m => m[1]);
  assert.deepEqual(rows.map(r => r.variant), variants, 'Review ClientMessage syntax before reporting');
  assert.equal(new Set(rows.map(r => r.name)).size, rows.length, 'Duplicate request tag');
  return rows;
}

function nativeCommands() {
  const registrations = [], declarations = new Map();
  for (const file of files(tauri, /\.rs$/)) {
    const src = uncomment(text(file));
    for (const match of src.matchAll(/#\[tauri::command(?:\([^)]*\))?\]\s*(?:#\[[^\]]+\]\s*)*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)\b/g)) {
      const name = match[1];
      if (!declarations.has(name)) declarations.set(name, []);
      declarations.get(name).push(ref(file, lineAt(src, match.index)));
    }
    for (const m of src.matchAll(/(?:tauri::)?generate_handler!\s*\[([\s\S]*?)\]\s*\)/g)) {
      const offset = m.index + m[0].indexOf('[') + 1;
      const body = m[1].replace(/#\[[^\]]+\]/g, s => ' '.repeat(s.length));
      for (const part of body.matchAll(/[^,]+/g)) {
        const target = part[0].trim();
        if (!target) continue;
        assert(/^(?:\w+::)*\w+$/.test(target), `Review registration ${target} in ${file}`);
        const name = target.split('::').at(-1);
        const line = lineAt(src, offset + part.index + part[0].indexOf(target));
        registrations.push({ name, target, scope: file.includes('/uninstall/') ? 'uninstall' : 'desktop', source: ref(file, line) });
      }
    }
  }
  assert(registrations.length > 0, 'No Tauri handler registrations');
  for (const r of registrations) r.definitions = declarations.get(r.name) ?? [];
  const registered = new Set(registrations.map(r => r.name));
  return {
    rows: registrations,
    unregistered: [...declarations].filter(([name]) => !registered.has(name)).map(([name, definitions]) => ({ name, definitions })),
  };
}

// Function-level anchors are review hints. Do not present a matching spelling
// (or even a matching function) as evidence that a caller reaches it.
const sources = new Map();
for (const entry of readdirSync(join(root, 'blood'), { withFileTypes: true })) {
  if (entry.isFile() && /^(?!.*_tests\.blood$)[\w-]+\.blood$/.test(entry.name)) {
    sources.set(entry.name, text(`blood/${entry.name}`));
  }
}
const functions = new Map();
for (const [file, raw] of sources) {
  const code = uncomment(raw);
  const defs = [...code.matchAll(/^(?:(?:priv|pub)\s+fn\s+([\w.]+)(?:<[^>\n]+>)?\s*\(|test\s+")/gm)];
  for (const [i, m] of defs.entries()) {
    if (!m[1]) continue;
    functions.set(`${file.slice(0,-6)}:${m[1]}`, {
      file: `blood/${file}`, line: lineAt(code, m.index), body: code.slice(m.index, defs[i+1]?.index),
    });
  }
}

function anchor(symbol, pattern) {
  const fn = functions.get(symbol);
  if (!fn) return null;
  const index = pattern ? fn.body.search(pattern) : 0;
  if (index < 0) return null;
  return ref(fn.file, fn.line + lineAt(fn.body, index) - 1);
}

const groups = {
  networking: '主機分享、裝置配對及雙機權限',
  turns: '對話、取消、重試與逐段事件',
  tools: '工具核准、螢幕授權與檔案',
  prefs: '設定區段、表單與版本衝突',
  provider: '模型供應商、登入和能力探測',
  memory: '記憶、知識庫與做夢',
  speech: '聽寫、翻譯、朗讀與本機喚醒',
  watch: '螢幕、遊戲搭話與封存',
  stream: '直播留言與 OBS',
  desktop: '視窗、隱私、快速對話與自啟動',
  avatar: '角色、主題和動畫',
  gpu: '顯示卡用量和預算',
  distribution: '安裝、輔助程式和更新',
  unknown: '新增項目，待人工分類',
};

const v1 = new Map(), native = new Map();
function map(table, group, names, symbols, remaining) {
  for (const name of words(names)) {
    assert(!table.has(name), `Duplicate mapping: ${name}`);
    table.set(name, { group, symbols: words(symbols), remaining });
  }
}
const wire = (...args) => map(v1, ...args);
const ui = (...args) => map(native, ...args);

wire('networking', 'hello', 'peers:greet peers:Host.exchange', '核對網路登入、斷線重連與權限邊界');
wire('networking', 'device.add device.list device.revoke', 'peers:Host.local devices:Registry.action_with_entropy', '驗證管理裝置、線上標記和撤銷中的連線');
wire('networking', 'status.get', 'engine:Host.handle', '比對 HostStatus 完整欄位及權限');
wire('turns', 'conversation.list conversation.create conversation.open conversation.delete', 'peers:Host.deliver history:History.list', '驗證重連快照、跨機事件順序與持久化');
wire('turns', 'conversation.remark', 'history:History.remark', '核對多裝置的搭話串歸屬與刪除');
wire('turns', 'turn.start turn.retry turn.trace', 'engine:chat history:History.record', '驗證串流、失敗重試、可見追蹤與重啟');
wire('turns', 'turn.cancel', 'approvals:resolve_call', '待核准時取消與模型生成中取消須分開驗收');
wire('tools', 'turn.approve trust.end', 'approvals:resolve_call tools:State.approve', '核對 lasting、圖片授權與跨連線撤回');
wire('tools', 'screen.offer', 'peers:Peer.new', '接受宣告不等於完成模型請求、同意及回圖');
wire('tools', 'file.add picture.get', 'attachments:Vault.apply', '驗證分段上傳、讀圖授權、web: 來源和尺寸');
wire('memory', 'memory.list memory.remove', 'engine:note notes:Library.apply', '核對跨工作階段的索引、刪除和復原');
wire('memory', 'dream.start dream.undo', 'dream:Library.dream dream_log:Library.undo', '驗證有模型時整理、去重、復原及失敗回滾');
wire('avatar', 'activity.watch', 'peers:Host.deliver', '訂閱以外還需驗證 actions 清單實際限制角色動作');
wire('speech', 'speech.get transcript.get speech.translate', 'voice:Settings.request', '分開驗證本機和配對端的語音權限及格式');
wire('prefs', 'settings.get settings.set settings.restart', 'settings:configuration settings:change', '驗證各 TOML 區段、衝突和重啟後讀回');
wire('prefs', 'settings.form', 'engine:note settings:preferences settings:prompt_form', '逐項核對 action、value 和權限；一個 read 案例不涵蓋全部表單');

// An empty symbol list explicitly means no reviewed equivalent.
// Map the actual Blood entry point, not a name guessed from the Rust API.
ui('networking', 'session use_remote_host use_embedded_host', 'desktop:transport desktop:embedded link:desktop', '驗證使用者切換主機、重連及配對資料隔離');
ui('networking', 'set_sharing', 'main:local loopback:listen', '檢查桌面分享開關、可達的綁定位址和停止分享');
ui('networking', 'find_hosts', 'discovery_udp:find_hosts discovery_udp:Answering.start', '查核區網探索、逾時與選取主機');
ui('networking', 'server_command', 'cli:execute', '確認命令白名單、回覆與桌面入口');
ui('prefs', 'settings', 'prefs_view_ui:draw settings:preferences', '逐欄核對主機與裝置設定的歸屬');
ui('prefs', 'prompt_profile', 'settings:prompt_form identity:Sync.apply', '核對 prompt_sync、衝突、備份與復原');
ui('prefs', 'open_data_folder pick_folder', 'dialogs:Dialogs.open_data_folder dialogs:Dialogs.pick_folder', '核對桌面選檔及資料夾權限');
ui('provider', 'list_models', 'model:models', '驗證各供應商的目錄與失敗訊息');
ui('provider', 'apply_model', 'settings:change provider_extra:measured', '核對端點、金鑰來源與不同模型協定');
ui('provider', 'probe_model model_capabilities', 'probe:form probe_verify:run', '實際探測工具、看圖、串流和上下文能力');
ui('provider', 'codex_status', 'codex_process:Provider.status', '專用 CLI 狀態，需另驗收真實登入');
ui('provider', 'codex_sign_in', 'codex_process:Provider.sign_in', '核對 Codex 登入、取消和失效恢復');
ui('memory', 'apply_memory set_dreaming', 'settings:persist settings:change', '驗證記憶供應商切換及做夢排程');
ui('memory', 'pick_notes', 'cli:notes', '核對選取筆記、匯入預覽及來源限制');
ui('tools', 'examine_reviewer', 'review:examine', '審核器設定與實際測驗分開驗收');
ui('tools', 'apply_commands apply_files apply_search', 'server_forms:server_form policies:Settings.apply_remote', '逐項驗證命令、檔案、搜尋和審核器設定，內建工具開關不足以證明相容');
ui('speech', 'apply_voice apply_hearing', 'voice:Settings.apply settings:persist', '核對輸入、輸出模型與本機憑證處理');
ui('speech', 'speak_local preview_local_voice', 'voice:Session.speak_local', '分別驗證朗讀、預覽和中止');
ui('speech', 'local_transcript release_local_ear', 'wake_live:Controller.stop voice:Settings.transcribe_local', '本機喚醒範本與一般聽寫不同，需驗證離線逐字辨識及釋放');
ui('gpu', 'local_vram gpu_report', 'vram_meter:measure gpu:video_settings', '驗證多顯示卡、驅動缺失和用量來源');
ui('gpu', 'vram_stress vram_budget', 'vram_stress:Stress.apply vram:Budget.apply', '確認預算與取消語義；本清冊不執行壓力測試');
ui('stream', 'audience_read audience_hide audience_set audience_clear', 'stream_chat:Inbox.apply stream_chat:Inbox.refresh', '核對連線來源、隱藏、去重和清除');
ui('stream', 'obs_status obs_set obs_pose obs_prank', 'companion_host:Runtime.obs obs:Bridge.pose obs:Bridge.prank', '核對 OBS 檔案生命週期與直播電腦的動作');
ui('desktop', 'privacy_status set_privacy', 'media:Client.voice_event winscreen:Screen.set_paused', '跨視窗驗證暫停、取消及復原期間資料清除');
ui('desktop', 'startup_mode set_startup', 'login:mode login:set', '核對登入模式、停用及其他程式項目保護');
ui('desktop', 'open_main open_quick', 'companion_host:Runtime.tick desktop:quick_step', '驗證已有視窗的焦點與切換');
ui('desktop', 'set_shortcut', 'shortcut:Binding.set', '核對快捷鍵衝突與實體按鍵');
ui('desktop', 'hide_quick size_quick', 'quick_window:Controller.hide quick_window:Controller.fit', '核對隱藏與調整視窗');
ui('desktop', 'get_quick_wake wake_listen_setting finish_quick_wake claim_quick_listen', 'wake_live:Controller.tick media:Client.ready_to_wake', '驗證快速對話一次性領取及全新錄音交接');
ui('avatar', 'avatar_passthrough avatar_walk avatar_halt avatar_drag avatar_menu avatar_bubble', 'pet:Companion.tick pet:Pet.input', '逐一驗證穿透、移動、選單與對話泡泡');
ui('avatar', 'theme themes theme_avatar use_theme set_avatar', 'pet:Companion.toggle_theme pet_sheet:load_sheet', '核對主題清單、選擇、角色偏好與持久化');
ui('avatar', 'save_theme import_sheet delete_theme', 'themes:theme_import themes:theme_create themes:theme_remove', '查核主題新增、圖片匯入、刪除和錯誤恢復');
ui('avatar', 'pet_draw', 'easel_cli:pet_draw', '僅匯出繪圖提示，未接上圖片生成服務');
ui('avatar', 'pet_status pet_cancel pet_import pet_character pet_use', 'easel:pet_import easel:pet_character easel:pet_use easel:pet_status easel:pet_cancel', '查核角色製作、預覽、取消、匯入及套用流程');
ui('avatar', 'preview_prank', 'obs:Bridge.prank', 'OBS 效果與桌面預覽需要分別驗證');
ui('watch', 'game_windows can_show_screen capture_screens', 'winscreen:Screen.select_game winscreen:Screen.screenshot', '查核遊戲視窗列舉、多螢幕與個別授權');
ui('watch', 'set_watch game_cue look_now answer_look last_look', 'screen_flow:Flow.control screen_flow:Flow.cue screen_flow:Flow.receive', '核對手動查看、定時查看及遠端委派結果');
ui('watch', 'rate_remark remark_preferences undo_remark_preference', 'screen_feedback_session:Session.rate screen_feedback_session:Session.preferences screen_feedback_session:Session.undo', '核對裝置隔離、到期、撤銷與使用者入口');
ui('watch', 'pending_remarks bind_remark remark_picture remark_threads forget_remarks', 'screen_archive:Archive.add screen_archive:Archive.picture screen_archive:Archive.forget', '驗證待綁定項目、對話索引和遺忘後無法再讀取');
ui('distribution', 'helper_status helper_install helper_pause helper_remove', 'helpers_host:helper_form helpers:Store.command', '核對輔助程式安裝、暫停、移除與狀態');
ui('distribution', 'update_status update_configure update_check update_postpone update_activity', 'update_runtime:Runtime.control update_runtime:Runtime.tick', '只檢查本機清單，線上更新與安裝未完成');
ui('distribution', 'update_prepare', 'update_prepare:prepare', '本機清單與安裝檔驗證，線上取得與套用仍缺');
ui('distribution', 'uninstall_manifest uninstall_apply uninstall_finish', 'uninstall:uninstall_manifest uninstall:uninstall_apply uninstall:uninstall_finish', '僅提供互動式終端的資料審查，未接上 NSIS 圖形介面');


// Keep the proof and the exact tested subset next to each other. The tests
// enter Host.local / Host.exchange with V1 envelopes, no CLI or socket.
// A denial is useful evidence but is never counted as a working happy path.
const cases = [];
function scenario(id, ok, denied, description, body) {
  cases.push({ id, ok: words(ok), denied: words(denied), description, body });
}

const helpers = String.raw`namespace loki.engine

priv fn fixture() -> Host {
    Host {
        token: "", path: "",
        journal: Journal { schema: 1, history: loki.history.History.new(), notes: loki.notes.Library.new() },
        settings: loki.context.Settings { model: "synthetic-model" },
        attention: loki.attention.Attention.new()
    }
}

priv fn packet(kind: str, data: str = "") -> str {
    envelope(.Some("test-id"), kind, data)
}

priv fn expect_packet(frame: str, kind: str) -> std.json.Value {
    let assert .Ok(reply) = try std.json.decode<Request>(frame)
    assert reply.v == 1 && reply.request_id == .Some("test-id")
    if kind.starts_with("!") {
        assert reply.kind == "error" && field(reply.data, "code") == kind[1..]
    } else { assert reply.kind == kind }
    move reply.data
}

priv fn ask(mut h: Host, kind: str, expected: str, data: str = "") -> std.json.Value
    needs { std.sys.Fs, std.sys.Random, std.sys.Clock, std.sys.Process, http.Client } {
    expect_packet(h.local(packet(kind, data)), expected)
}

priv fn login_fixture(mut h: Host) needs { std.sys.Fs, std.sys.Random, std.sys.Clock, std.sys.Process, http.Client } {
    let welcome = ask(mut h, "hello", "welcome", r#"{"device_name":"fixture","token":""}"#)
    assert welcome.get_view("owner") is .Some(flag) && flag.as_bool() == .Some(true)
}

priv fn open_fixture(mut h: Host) needs { std.sys.Fs, std.sys.Random, std.sys.Clock, std.sys.Process, http.Client } {
    let room = ask(mut h, "conversation.create", "conversation.changed")
    assert room.get_view("conversation") is .Some(item) && field(item, "id") == "blood-1"
}

priv fn stub_response() needs { http.ClientStubCtrl } {
    http.ClientStubCtrl.on_post("/v1/chat/completions", 200,
        r#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"合成回覆"}}]}"#)
}
`;

scenario('start', 'hello status.get', '', '未登入拒絕、擁有者握手、狀態模型與 request_id', String.raw`
    let _ = ask(mut h, "status.get", "!unauthorized")
    login_fixture(mut h)
    let response = ask(mut h, "status.get", "status")
    assert field(response.get("status")?, "model") == "synthetic-model"
    assert http.ClientStubCtrl.request_count() == 0
`);

scenario('conversation', 'conversation.create conversation.list conversation.open conversation.delete turn.start turn.trace', '',
  '建立、列舉、單次模型呼叫、冪等、快照、刪除後追蹤失效。只檢查記憶體內 Journal 編解碼', String.raw`
    login_fixture(mut h)
    open_fixture(mut h)
    let list = ask(mut h, "conversation.list", "conversation.list")
    assert field(list.get("items")?.at(0)?, "id") == "blood-1"
    stub_response()
    let request = r#"{"conversation_id":"blood-1","turn_id":"t","text":"synthetic-user"}"#
    let first = ask(mut h, "turn.start", "turn.status", request)
    assert field(first.get("turn")?, "reply_text") == "合成回覆"
    assert ask(mut h, "turn.start", "turn.status", request) == first
    assert http.ClientStubCtrl.request_count() == 1
    let encoded = std.json.encode(h.journal)
    let fresh = fixture()
    fresh.journal = std.json.decode<Journal>(encoded)?
    login_fixture(mut fresh)
    let room = r#"{"id":"blood-1"}"#
    let snapshot = ask(mut fresh, "conversation.open", "conversation.snapshot", room)
    assert field(snapshot.get("turns")?.at(0)?, "reply_text") == "合成回覆"
    let turn = r#"{"turn_id":"t"}"#
    let trace = ask(mut fresh, "turn.trace", "turn.trace", turn)
    assert trace.encode().contains("model_called") && !trace.encode().contains("synthetic-user")
    let _ = ask(mut fresh, "conversation.delete", "ok", room)
    let _ = ask(mut fresh, "turn.trace", "!not_found", turn)
`);

scenario('retry', 'turn.retry', '', '失敗回合重試沿用位置，重送同一 ID 不重新呼叫模型', String.raw`
    login_fixture(mut h)
    open_fixture(mut h)
    http.ClientStubCtrl.on_post("/v1/chat/completions", 200,
        r#"{"choices":[{"finish_reason":"length","message":{"content":""}}]}"#)
    let a = ask(mut h, "turn.start", "turn.status", r#"{"turn_id":"a","conversation_id":"blood-1","text":"fixture"}"#)
    assert field(a.get("turn")?, "status") == "failed"
    let request = r#"{"turn_id":"b","retry_of":"a"}"#
    let again = ask(mut h, "turn.retry", "turn.status", request)
    assert again.get("turn")?.get("attempt")?.as_u64() == .Some(2)
    assert again.get("turn")?.get("position")? == a.get("turn")?.get("position")?
    assert ask(mut h, "turn.retry", "turn.status", request) == again
    assert http.ClientStubCtrl.request_count() == 2
`);

scenario('devices', 'device.add device.list device.revoke', '', '固定測試亂數配對、非擁有者拒絕管理、撤銷使該 Peer 失效', String.raw`
    login_fixture(mut h)
    let added = ask(mut h, "device.add", "device.added", r#"{"name":"guest"}"#)
    let token = field(added, "token")
    let id = field(added.get("device")?, "id")
    assert !token.is_empty() && !id.is_empty() && !std.json.encode(h.journal).contains(token)
    let devices = ask(mut h, "device.list", "device.list")
    assert devices.get("items")?.len() == 1 && !devices.encode().contains(token)
    let guest = Peer.new()
    let auth = std.json.encode(token)
    let joined = h.exchange(mut guest, packet("hello", "{\"token\":$auth,\"device_name\":\"guest\"}"))
    assert expect_packet(joined, "welcome").get("owner")?.as_bool() == .Some(false)
    let _ = expect_packet(h.exchange(mut guest, packet("device.list")), "!forbidden")
    let _ = ask(mut h, "device.revoke", "ok", "{\"id\":\"$id\"}")
    assert h.revoked(guest)
    assert ask(mut h, "device.list", "device.list").get("items")?.len() == 0
`);

scenario('events', 'activity.watch screen.offer', '', '兩個記憶體 Peer 的訂閱隔離、watch 廣播與 offer 旗標；不含實際網路或截圖', String.raw`
    h.token = "fixture-only"
    let a = Peer.new()
    let b = Peer.new()
    let greet = packet("hello", r#"{"token":"fixture-only","device_name":"fixture"}"#)
    let _ = expect_packet(h.exchange(mut a, greet), "welcome")
    let _ = expect_packet(h.exchange(mut b, greet), "welcome")
    let _ = expect_packet(h.exchange(mut a, packet("conversation.create")), "conversation.changed")
    let _ = expect_packet(h.exchange(mut a, packet("conversation.open", r#"{"id":"blood-1"}"#)), "conversation.snapshot")
    stub_response()
    let request = packet("turn.start", r#"{"turn_id":"s","conversation_id":"blood-1","text":"fixture"}"#)
    let _ = expect_packet(h.exchange(mut a, request), "turn.status")
    let events = h.take_events()
    let found = false
    for event in events {
        let e = std.json.decode<Request>(event)?
        if e.kind != "turn.status" { continue }
        assert e.request_id.is_none() && h.deliver(a, event) && !h.deliver(b, event)
        let _ = expect_packet(h.exchange(mut b, packet("activity.watch", r#"{"actions":[]}"#)), "ok")
        assert h.deliver(b, event)
        found = true
    }
    assert found
    let _ = expect_packet(h.exchange(mut a, packet("screen.offer")), "ok")
    assert a.screen && !b.screen
`);

scenario('tools', 'turn.cancel trust.end', 'turn.approve', '取消待核准回合、拒絕過期核准、結束信任回覆；未測生成中取消', String.raw`
    login_fixture(mut h)
    open_fixture(mut h)
    h.journal.tools_enabled = true
    http.ClientStubCtrl.on_post("/v1/chat/completions", 200,
        r#"{"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","content":null,"tool_calls":[{"id":"a","type":"function","function":{"name":"current_time","arguments":"{}"}}]}}]}"#)
    let turn = ask(mut h, "turn.start", "turn.status", r#"{"turn_id":"t","conversation_id":"blood-1","text":"fixture"}"#)
    assert field(turn.get("turn")?, "status") == "awaiting_approval"
    let _ = ask(mut h, "turn.cancel", "turn.status", r#"{"turn_id":"t"}"#)
    let snapshot = ask(mut h, "conversation.open", "conversation.snapshot", r#"{"id":"blood-1"}"#)
    assert field(snapshot.get("turns")?.at(0)?, "status") == "cancelled"
    let _ = ask(mut h, "turn.approve", "!not_pending", r#"{"turn_id":"t","call_id":"a","allow":true}"#)
    let _ = ask(mut h, "trust.end", "ok", r#"{"conversation_id":"blood-1"}"#)
    assert http.ClientStubCtrl.request_count() == 1
`);

scenario('settings', 'settings.get settings.set settings.form', 'settings.restart',
  '讀取表單、修改人格、拒絕舊版本、普通配對端禁止重載。未測實際重啟', String.raw`
    login_fixture(mut h)
    let data = ask(mut h, "settings.form", "settings.form", r#"{"action":"read","value":null}"#)
    assert field(data.get("value")?.get("model")?, "model") == "synthetic-model"
    let section = r#"{"section":"personality"}"#
    let before = ask(mut h, "settings.get", "settings.value", section)
    let old = std.json.encode(field(before, "text"))
    let change = "{\"section\":\"personality\",\"text\":\"new fixture\",\"previous\":$old}"
    let _ = ask(mut h, "settings.set", "settings.value", change)
    let _ = ask(mut h, "settings.set", "!conflict", change)
    assert field(ask(mut h, "settings.get", "settings.value", section), "text") == "new fixture"
    h.token = "fixture-only"
    let guest = Peer.new()
    let _ = expect_packet(h.exchange(mut guest, packet("hello", r#"{"token":"fixture-only","device_name":"guest"}"#)), "welcome")
    let _ = expect_packet(h.exchange(mut guest, packet("settings.restart")), "!forbidden")
`);

scenario('memory', 'memory.list memory.remove', 'dream.start dream.undo',
  '匯入合成記憶、列舉與移除；僅測停用做夢和無效變更 ID', String.raw`
    login_fixture(mut h)
    let _ = ask(mut h, "settings.form", "settings.form", r#"{"action":"memory_import","value":["synthetic memory"]}"#)
    let before = ask(mut h, "memory.list", "memory.list")
    let id = field(before.get("items")?.at(0)?, "id")
    assert !id.is_empty()
    let _ = ask(mut h, "memory.remove", "ok", "{\"id\":\"$id\"}")
    assert ask(mut h, "memory.list", "memory.list").get("items")?.len() == 0
    let _ = ask(mut h, "dream.start", "!no_dreams")
    let _ = ask(mut h, "dream.undo", "!invalid_change", r#"{"change_id":"missing"}"#)
`);

scenario('media', 'speech.translate', 'speech.get transcript.get',
  '模擬日文翻譯；朗讀與辨識僅測停用時的錯誤', String.raw`
    login_fixture(mut h)
    let input = r#"{"text":"你好"}"#
    let _ = ask(mut h, "speech.get", "!speech_failed", input)
    let _ = ask(mut h, "transcript.get", "!transcript_failed", r#"{"audio":"","media_type":"audio/wav"}"#)
    assert http.ClientStubCtrl.request_count() == 0
    http.ClientStubCtrl.on_post("/v1/chat/completions", 200,
        r#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"こんにちは。"}}]}"#)
    let result = ask(mut h, "speech.translate", "speech.translated", input)
    assert field(result, "text") == "こんにちは。"
`);

scenario('attachments', 'file.add conversation.remark', 'picture.get',
  '合成文字附件、紀錄搭話及未知回合取圖拒絕；未驗證成功讀圖', String.raw`
    login_fixture(mut h)
    open_fixture(mut h)
    let file = ask(mut h, "file.add", "file.added", r#"{"conversation_id":"blood-1","name":"demo.txt","data":"YQ=="}"#)
    assert field(file, "path") == "/inbox/blood-1/demo.txt"
    let remark = ask(mut h, "conversation.remark", "turn.status",
        r#"{"turn_id":"remark-0123456789abcdef0123456789abcdef","text":"合成搭話"}"#)
    assert field(remark.get("turn")?, "reply_text") == "合成搭話"
    let _ = ask(mut h, "picture.get", "!not_found", r#"{"turn_id":"missing","src":"web:1"}"#)
`);

scenario('non_openai', 'settings.form', '', '非 OpenAI 模型的 capabilities 回覆空物件且不發出請求', String.raw`
    login_fixture(mut h)
    let data = ask(mut h, "settings.form", "settings.form",
        r#"{"action":"capabilities","value":{"kind":"anthropic_compatible","base_url":"http://127.0.0.1:9/v1","names":["fixture"]}}"#)
    assert data.get("value")?.encode() == "{}"
    assert http.ClientStubCtrl.request_count() == 0
`);


// Extra positive paths use an inert turn and tiny audio/image samples. No
// credentials, local device, live process, account or filesystem are needed.
scenario('approve', 'turn.approve', '', '完成一次核准並拒絕再次使用，模型的 ID 不具授權力', String.raw`
    login_fixture(mut h)
    open_fixture(mut h)
    h.journal.tools_enabled = true
    http.ClientStubCtrl.on_post("/v1/chat/completions", 200,
        r#"{"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","content":null,"tool_calls":[{"id":"a","type":"function","function":{"name":"current_time","arguments":"{}"}}]}}]}"#)
    let pending = ask(mut h, "turn.start", "turn.status", r#"{"turn_id":"t","conversation_id":"blood-1","text":"fixture"}"#)
    let call = field(pending.get("turn")?.get("pending")?, "call_id")
    assert !call.is_empty() && call != "a"
    http.ClientStubCtrl.clear_routes()
    stub_response()
    let yes = "{\"turn_id\":\"t\",\"call_id\":\"$call\",\"allow\":true,\"lasting\":false}"
    let reply = ask(mut h, "turn.approve", "turn.status", yes)
    assert field(reply.get("turn")?, "reply_text") == "合成回覆"
    let _ = ask(mut h, "turn.approve", "!not_pending", yes)
`);

scenario('reload', 'settings.restart', '', '擁有者重新讀取空白合成資料，另有 SQLite 持久化驗收', String.raw`
    login_fixture(mut h)
    let _ = ask(mut h, "settings.restart", "ok")
    let status = ask(mut h, "status.get", "status")
    assert field(status.get("status")?, "model") == "synthetic-model"
`);

scenario('consolidate', 'dream.start dream.undo', '', '由使用者明說的內容產生一筆記憶，復原後項目消失', String.raw`
    login_fixture(mut h)
    open_fixture(mut h)
    std.sys.Clock.Test.advance(std.time.millis(22000))
    h.journal.dreams = true
    assert h.journal.history.append(loki.history.Turn {
        id: "cat", conversation_id: "blood-1", position: 1, status: "completed",
        user_text: "我家的貓叫豆豆", reply_text: "真可愛", device: "test", created_at: 1, finished_at: 2
    })
    http.ClientStubCtrl.on_post("/v1/chat/completions", 200, r#"{"choices":[{"message":{"content":"{\"do\":\"add\",\"fact\":\"養了一隻叫豆豆的貓\",\"quote\":\"我家的貓叫豆豆\"}"}}]}"#)
    let _ = ask(mut h, "dream.start", "dreamt")
    let before = ask(mut h, "memory.list", "memory.list")
    let key = field(before.get("changes")?.at(0)?, "id")
    assert !key.is_empty() && before.get("items")?.len() == 1
    let _ = ask(mut h, "dream.undo", "ok", "{\"change_id\":\"$key\"}")
    let after = ask(mut h, "memory.list", "memory.list")
    assert after.get("items")?.len() == 0 && after.get("changes")?.len() == 0
`);

scenario('sound', 'speech.get transcript.get', '', '合成語音欄位與 WAV 聽寫往返，真實錄音和音效卡另驗', String.raw`
    login_fixture(mut h)
    let _ = ask(mut h, "settings.form", "settings.form", r#"{"action":"voice","value":{"voice":{"kind":"openai_compatible","model":"mock","voice":"合成","format":"mp3"},"hearing":{"kind":"openai_compatible","model":"mock","language":"zh"}}}"#)
    http.ClientStubCtrl.on_post("/v1/audio/speech", 200, "ID3sample")
    let audio = ask(mut h, "speech.get", "speech", r#"{"text":"合成"}"#)
    assert field(audio, "audio") == "SUQzc2FtcGxl"
    let b = std.bytes.Bytes.new()
    b.push_str("RIFF")
    b.push_u32_le(996)
    b.push_str("WAVEfmt ")
    b.push_u32_le(16)
    b.push_u16_le(1)
    b.push_u16_le(1)
    b.push_u32_le(48000)
    b.push_u32_le(96000)
    b.push_u16_le(2)
    b.push_u16_le(16)
    b.push_str("data")
    b.push_u32_le(960)
    for _ in 0..240 {
        b.push_u16_le(10000)
        b.push_u16_le(55536)
    }
    let wav = std.enc.base64_str(std.bytes.Bytes.into_vec(move b), .Standard)
    http.ClientStubCtrl.on_post("/v1/audio/transcriptions", 200, r#"{"text":"合成聽寫"}"#)
    let transcript = ask(mut h, "transcript.get", "transcript", "{\"audio\":\"$wav\",\"media_type\":\"audio/wav\"}")
    assert field(transcript, "text") == "合成聽寫"
`);

scenario('picture', 'picture.get', '', '上傳合成 PNG 並從對應對話取回圖片與尺寸', String.raw`
    login_fixture(mut h)
    open_fixture(mut h)
    let file = ask(mut h, "file.add", "file.added", r#"{"conversation_id":"blood-1","name":"test.png","data":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP4z8DwHwAFAAH/VscvDQAAAABJRU5ErkJggg=="}"#)
    assert field(file, "path") == "/inbox/blood-1/test.png"
    stub_response()
    let _ = ask(mut h, "turn.start", "turn.status", r#"{"conversation_id":"blood-1","turn_id":"pic","text":"test.png"}"#)
    let pic = ask(mut h, "picture.get", "picture", r#"{"turn_id":"pic","src":"/inbox/blood-1/test.png"}"#)
    assert field(pic, "media_type") == "image/png" && pic.get("width")?.as_u64() == .Some(1)
`);

const prefix = 'v024_inventory_';
const testFile = 'inventory_tests.blood';
function testSource() {
  return helpers + cases.map(c => `
test "${prefix}${c.id}" {
  provide { std.sys.Process.Test, std.sys.Fs.Empty, std.sys.Random.Fixed, ${c.id === "consolidate" ? "std.sys.Clock.Test" : "std.sys.Clock.Fixed"},
            http.Client.Stub(http.ClientStubConfig.empty()) } {
    let h = fixture()
${c.body}
  }
}
`).join('');
}

// No testing pre-built executables. Copy the exact production sources indexed
// above plus local path dependencies. Never copy profiles or existing tests.
// The generated tests have no environment, network, subprocess or device layer.
function probe() {
  const lab = realpathSync(resolve(root, '../.build/blood-lab'));
  const home = join(lab, 'win-0.0.28');
  const base = join(lab, 'p2-coverage');
  mkdirSync(base, { recursive: true });
  assert.equal(realpathSync(base), base, 'Unexpected scratch symlink');
  const tmp = mkdtempSync(join(base, 'probe-'));
  try {
    const put = (file, data) => {
      const dest = join(tmp, file);
      mkdirSync(dirname(dest), { recursive: true });
      writeFileSync(dest, data, { flag: 'wx' });
    };
    for (const [file, data] of sources) {
      put(file, file === 'package.blood' ? data.replace(/^\s*entry:[^\n]*$/m, '') : data);
    }
    put('package.lock', text('blood/package.lock'));
    for (const file of files('blood/platform', /\.(?:blood|c|h)$/)) {
      if (!file.endsWith('_tests.blood')) put(file.slice('blood/'.length), text(file));
    }
    put(testFile, testSource());
    const env = {
      SystemRoot: process.env.SystemRoot, WINDIR: process.env.WINDIR, ComSpec: process.env.ComSpec,
      PATH: [join(home, 'bin'), join(lab, 'llvm/bin'), process.env.PATH].join(';'),
      TMP: tmp, TEMP: tmp, BLOOD_HOME: join(lab, 'home'), BLOOD_CPU: 'generic',
      BLOOD_CACHE_DIR: join(lab, 'cache'), BLOOD_CACHE: join(lab, 'cache'),
      BLOOD_CC: join(lab, 'llvm/bin/clang.exe'),
    };
    const result = spawnSync(join(home, 'bin/blood.exe'),
      ['--frozen', '--json', 'test', '--engine', 'native', '--release', '-k', prefix],
      { cwd: tmp, env, encoding: 'utf8', windowsHide: true, maxBuffer: 4 * 1024 * 1024 });
    if (result.error) throw result.error;
    let run;
    try { run = JSON.parse(result.stdout); } catch {
      throw Error((result.stderr || result.stdout || 'Blood did not return results').slice(0, 620));
    }
    if (!run.choices?.length) throw Error((result.stderr || result.stdout).slice(0, 620));
    assert(run.choices.every(c => c.path === testFile && c.name.startsWith(`loki.engine.${prefix}`)), 'Unexpected test selection');
    const results = cases.map(({ body, ...desc }) => {
      const match = run.choices.filter(c => c.name === `loki.engine.${prefix}${desc.id}`);
      const obs = match[0]?.observation;
      const pass = match.length === 1 && !match[0].refusal && obs?.stop === 'Complete' && obs.ran === 1;
      return { ...desc, pass, ...(!pass && { reason: (obs?.detail || match[0]?.refusal || 'not executed').slice(0, 220) }) };
    });
    if (result.status !== 0 || !run.ok || run.passed !== cases.length || results.some(r => !r.pass)) {
      process.exitCode = 1;
      if (results.every(r => r.pass)) throw Error('Inconsistent Blood result counters');
    }
    return results;
  } finally {
    if (dirname(tmp) === base && basename(tmp).startsWith('probe-') && realpathSync(tmp) === tmp) {
      rmSync(tmp, { recursive: true });
    }
  }
}


// settings.form multiplexes several protocols. Follow Rust's dispatch arms
// separately, including the explicit legacy game_memory alias.
function formActions() {
  const actions = new Map();
  for (const [path, start, end] of [
    ['crates/server/src/remote.rs', /pub\(crate\) async fn form\(/, /^#\[cfg\(test\)\]/m],
    ['crates/server/src/knowledge.rs', /const ACTIONS:/, /\];/],
  ]) {
    const src = uncomment(text(path));
    const begin = src.search(start);
    assert(begin >= 0, `Cannot find settings dispatcher: ${path}`);
    const rest = src.slice(begin), stop = rest.search(end);
    const body = stop < 0 ? rest : rest.slice(0, stop);
    for (const m of body.matchAll(/^.*$/gm)) {
      if (path.endsWith('remote.rs') && !/if (?:action == |matches!\(action, )|^\s*"[a-z_]+"(?:\s*\|\s*"[a-z_]+")*\s*=>/.test(m[0])) continue;
      const selector = m[0].split(/=>|\)\s*\{/)[0];
      for (const token of selector.matchAll(/"([a-z_]+)"/g)) {
        if (!actions.has(token[1])) actions.set(token[1], ref(path, lineAt(src, begin + m.index)));
      }
    }
  }
  const paths = ['engine:Host.handle', 'gpu:gpu_request', 'identity:Sync.apply',
    'knowledge_game:Library.game_apply', 'notes:Library.dispatch'];
  return [...actions].map(([name, source]) => {
    const pattern = new RegExp(`(?:==\\s*|^\\s*|\\|\\s*)"${name}"(?:\\s*(?:\\||=>|if\\b|\\{)|\\s*$)`, 'm');
    const anchors = paths.map(key => anchor(key, pattern)).filter(Boolean);
    return { name, source, anchors, ...(name === 'game_memory' && { aliasOf: 'game_knowledge' }) };
  });
}

function inspect(row, mapping, runs) {
  const entry = mapping.get(row.name) ?? { group: 'unknown', symbols: [], remaining: '新增項目需核對行為' };
  const anchors = entry.symbols.map(symbol => ({ symbol, source: anchor(symbol) }));
  let dispatch;
  if (mapping === v1) {
    const tag = row.name.replaceAll('.', '\\.');
    dispatch = anchor('engine:Host.handle', row.name === 'hello'
      ? /return greet\(mut host, req\)/
      : new RegExp(`^\\s*(?:"[^"]+"\\s*\\|\\s*)*"${tag}"[^\\n]*=>`, 'm'));
  }
  const mapped = mapping === v1 ? !!dispatch : anchors.some(a => !!a.source);
  const exercised = runs.filter(r => r.ok.includes(row.name) || r.denied.includes(row.name));
  const checks = exercised.filter(r => r.pass);
  const evidence = checks.some(r => r.ok.includes(row.name)) ? 'scenario'
    : checks.length ? 'rejection-only' : exercised.length ? 'failed' : 'untested';
  return { ...row, group: entry.group, dispatch, anchors,
    review: mapped ? 'partial' : 'unmapped', remaining: entry.remaining,
    evidence, tests: exercised.map(r => r.id) };
}

// Keep this priority conditional on all three executable source anchors. New
// transport work should invalidate the observation rather than inherit a green
// or red verdict just because the old files still exist.
function priorities() {
  const items = [];
  const shell = `${tauri}/shell.rs`, original = uncomment(text(shell));
  const sharing = original.search(/if self\.prefs\.sharing\s*\{\s*SocketAddr::from\(\(Ipv4Addr::UNSPECIFIED/);
  const launch = anchor('main:local', /loki\.loopback\.serve\(/);
  const binding = anchor('loopback:listen', /std\.sys\.Net\.listen\(\.V4\s*\{\s*ip:\s*std\.sys\.Ipv4Addr\.LOCALHOST/);
  if (sharing >= 0 && launch && binding) {
    items.push({ area: 'networking', evidence: 'source',
      detail: '雙機分享優先。原版啟用分享時使用 IPv4 UNSPECIFIED。Blood --serve 這條路徑只監聽 LOCALHOST，另一台電腦無法直連。需驗證桌面開關、配對、撤銷與停止分享。',
      sources: [ref(shell, lineAt(original, sharing)), launch, binding] });
  }
  return items;
}

function inventory(dynamic) {
  const version = /^\[workspace\.package\]\s*\nversion\s*=\s*"([^"]+)"/m.exec(text('Cargo.toml'))?.[1];
  assert.equal(version, '0.3.24', 'Baseline changed; review the mappings and fixtures');
  const tags = requests(text(protocol));
  const commands = nativeCommands();
  const forms = formActions();
  const runs = dynamic ? probe() : [];
  const rows = tags.map(row => inspect(row, v1, runs));
  const desktop = commands.rows.map(row => inspect(row, native, []));
  const all = [...rows, ...desktop];
  const obsolete = (map, rows) => [...map.keys()].filter(key => !rows.some(r => r.name === key));
  const stale = [...obsolete(v1, rows), ...obsolete(native, desktop),
    ...all.flatMap(r => r.anchors.filter(a => !a.source).map(a => a.symbol))];
  const counts = (list, prop) => Object.fromEntries([...new Set(list.map(r => r[prop]))].map(
    k => [k, list.filter(r => r[prop] === k).length]));
  return {
    version, dynamic, notes: [
      'partial = 找到分派或人工對應，尚未證明整個功能相容。unmapped = 尚無經審查的對應。',
      'scenario = 指定合成案例通過。rejection-only = 只驗證拒絕路徑。兩者都不代表完整相容。',
      '未開網路、未測硬體或實際資料庫。Peer 只測記憶體內分派，Journal 只測 JSON 往返。'
    ],
    summary: { requests: rows.length, requestReview: counts(rows, 'review'), requestEvidence: counts(rows, 'evidence'),
      commands: counts(desktop, 'scope'), commandReview: counts(desktop, 'review'), formActions: forms.length },
    priorities: priorities(runs), groups, tests: runs, requests: rows, commands: desktop,
    formActions: forms, unregistered: commands.unregistered, stale: [...new Set(stale)],
  };
}

function print(report, details) {
  const s = report.summary;
  console.log(`LOKI ${report.version} → Blood｜V1 ${s.requests}，settings.form ${s.formActions} 個動作，Tauri 主程式 ${s.commands.desktop}、解除安裝 ${s.commands.uninstall}`);
  console.log(`對應待驗證：V1 ${s.requestReview.partial ?? 0}，原生指令 ${s.commandReview.partial ?? 0}。未找到對應：V1 ${s.requestReview.unmapped ?? 0}，原生指令 ${s.commandReview.unmapped ?? 0}。`);
  if (report.dynamic) {
    const e = s.requestEvidence;
    console.log(`隔離案例 ${report.tests.filter(t => t.pass).length}/${report.tests.length}（含拒絕情境）。V1 成功情境 ${e.scenario ?? 0}，僅拒絕 ${e['rejection-only'] ?? 0}，失敗或未測 ${(e.failed ?? 0) + (e.untested ?? 0)}。`);
    console.log(report.notes[2]);
    for (const t of report.tests.filter(t => !t.pass)) console.log(`  FAIL ${t.id} — ${t.reason.split('\n')[0]}`);
  } else console.log('本次只整理原始碼。加 --probe 執行隔離測試。');
  for (const g of report.priorities) console.log(`${g.detail}\n  ${g.sources.join(' · ')}`);
  const missingForms = report.formActions.filter(f => !f.anchors.length);
  if (missingForms.length) console.log(`表單尚無直接對應：${missingForms.map(f => f.name).join(', ')}`);
  const rows = [...report.requests, ...report.commands];
  for (const [key, title] of Object.entries(groups)) {
    const inGroup = rows.filter(r => r.group === key);
    const missing = inGroup.filter(r => r.review === 'unmapped');
    if (!inGroup.length || (!details && !missing.length)) continue;
    console.log(`${title}　${details ? '' : '待對應 ' + missing.map(r => r.name).join(', ')}`);
    if (details) for (const r of inGroup) {
      const links = [r.source, r.dispatch, ...r.anchors.map(a => a.source)].filter(Boolean);
      console.log(`  ${r.name} [${r.review} / ${r.evidence}] ${r.remaining} (${links.join(', ')})`);
    }
  }
  if (report.stale.length) console.log('需重審對應', report.stale.join(', '));
  if (report.unregistered.length) console.log('已宣告但未註冊', report.unregistered.map(c => c.name).join(', '));
  if (!details) console.log('案例只涵蓋列明的行為。--details 逐項顯示，--json 提供來源行號與案例範圍。');
}

const args = new Set(process.argv.slice(2));
assert([...args].every(arg => ['--details','--json','--probe'].includes(arg)), 'usage: node coverage.mjs [--details | --json] [--probe]');
const report = inventory(args.has('--probe'));
if (args.has('--json')) console.log(JSON.stringify(report, null, 2));
else print(report, args.has('--details'));
if (args.has('--probe') && report.tests.some(t => !t.pass)) process.exitCode = 1;
