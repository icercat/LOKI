-- Loki | A transparent OBS input, with one shared local atlas for all scenes.
local obs = obslua
local bit = require("bit")
local root = script_path()
local width, height = 1920, 1080
local sheet, revision, state
local prank_seconds = 4 -- Match PRANK_DURATION in the local OBS bridge.
local source = {
    id = "loki_companion_v1",
    type = obs.OBS_SOURCE_TYPE_INPUT,
    output_flags = bit.bor(obs.OBS_SOURCE_VIDEO, obs.OBS_SOURCE_CUSTOM_DRAW)
}

function script_description()
    return "在現有場景的「來源」新增「Loki 漫步角色」。到 Loki 設定 → 主題啟用 OBS 角色。只顯示角色，不擷取桌面、對話或聲音。"
end

local function clamp(v, low, high)
    return math.max(low, math.min(high, v))
end

local function canvas()
    local info = obs.obs_video_info()
    if obs.obs_get_video_info(info) and info.base_width > 0 and info.base_height > 0 then
        width, height = info.base_width, info.base_height
    end
end

local function action(data, name)
    local a = obs.obs_data_get_obj(data, name)
    if not a then return nil end
    local move = {
        row = obs.obs_data_get_int(a, "row"),
        count = obs.obs_data_get_int(a, "frames"),
        fps = obs.obs_data_get_double(a, "fps"),
        repeatable = obs.obs_data_get_bool(a, "loop")
    }
    obs.obs_data_release(a)
    if move.row >= 0 and move.row < 64 and move.count > 0 and move.count <= 64
        and move.fps >= 0.1 and move.fps <= 60 then return move end
end

local function read_prank(data)
    local cue = obs.obs_data_get_obj(data, "prank")
    if not cue then return end
    local kind = obs.obs_data_get_string(cue, "kind")
    local started = obs.obs_data_get_int(cue, "started")
    local pose = action(cue, "pose")
    obs.obs_data_release(cue)
    if kind ~= "trio" and kind ~= "teleport" and kind ~= "flip" then return end
    -- Wall time rejects old snapshots even after an OBS restart. The cue
    -- has its own timestamp, independent of the normal pose heartbeat.
    local age = os.time() - started
    if age < 0 or age > prank_seconds or not pose then return end
    return { kind = kind, started = started, pose = pose, age = age }
end

local function read_state()
    local data = obs.obs_data_create_from_json_file(root .. "avatar.json")
    if not data then return nil end
    local frame = obs.obs_data_get_obj(data, "frame")
    local s = {
        rev = obs.obs_data_get_string(data, "revision"),
        w = frame and obs.obs_data_get_int(frame, "width") or 0,
        h = frame and obs.obs_data_get_int(frame, "height") or 0,
        idle = action(data, "idle"), walk = action(data, "walk"), pose = action(data, "pose"),
        busy = obs.obs_data_get_bool(data, "busy"),
        prank = read_prank(data),
        updated = obs.obs_data_get_int(data, "updated")
    }
    if frame then obs.obs_data_release(frame) end
    obs.obs_data_release(data)
    if s.w < 1 or s.h < 1 or s.w > 1024 or s.h > 1024 or not s.idle or s.rev == "" then return nil end
    -- A crashed or closed app must never leave a speaking pose on air.
    if not s.pose or math.abs(os.time() - s.updated) > 6 then s.busy = false end
    return s
end

-- No disk access during rendering. Idle animation and walking run entirely in OBS.
local function poll()
    canvas()
    state = read_state()
end

local function release()
    if sheet then
        obs.obs_enter_graphics()
        obs.gs_texture_destroy(sheet)
        obs.obs_leave_graphics()
    end
    sheet, revision = nil, nil
end

function script_load()
    poll()
    obs.timer_add(poll, 200)
end

function script_unload()
    obs.timer_remove(poll)
    release()
end

function source.get_name() return "Loki 漫步角色" end
function source.get_width() return width end
function source.get_height() return height end

function source.get_defaults(settings)
    obs.obs_data_set_default_bool(settings, "roam", true)
    obs.obs_data_set_default_int(settings, "size", 148)
    obs.obs_data_set_default_int(settings, "speed", 90)
    obs.obs_data_set_default_int(settings, "left", 3)
    obs.obs_data_set_default_int(settings, "right", 97)
    obs.obs_data_set_default_int(settings, "bottom", 2)
end

function source.get_properties()
    local props = obs.obs_properties_create()
    obs.obs_properties_add_bool(props, "roam", "閒置時走動")
    obs.obs_properties_add_int_slider(props, "size", "角色高度（1080p 像素）", 48, 440, 2)
    obs.obs_properties_add_int_slider(props, "speed", "步速（1080p 像素／秒）", 20, 300, 5)
    obs.obs_properties_add_int_slider(props, "left", "走動左界（%）", 0, 100, 1)
    obs.obs_properties_add_int_slider(props, "right", "走動右界（%）", 0, 100, 1)
    obs.obs_properties_add_int_slider(props, "bottom", "距離底部（%）", 0, 100, 1)
    return props
end

function source.update(d, settings)
    d.roam = obs.obs_data_get_bool(settings, "roam")
    d.size = clamp(obs.obs_data_get_int(settings, "size"), 48, 440)
    d.speed = clamp(obs.obs_data_get_int(settings, "speed"), 20, 300)
    local l = clamp(obs.obs_data_get_int(settings, "left"), 0, 100)
    local r = clamp(obs.obs_data_get_int(settings, "right"), 0, 100)
    d.left, d.right = math.min(l, r) / 100, math.max(l, r) / 100
    d.bottom = clamp(obs.obs_data_get_int(settings, "bottom"), 0, 100) / 100
end

function source.create(settings, owner)
    local d = { dir = 1, rest = 1.2, time = 0, stride = 0 }
    source.update(d, settings)
    return d
end

-- OBS releases the Lua reference for an instance through this callback.
-- The atlas is shared, so it lives until the script unloads or the theme changes.
function source.destroy(d) end

local function prank_progress(d, cue, seconds)
    if not cue then return end
    if d.started ~= cue.started then
        -- Never start a stale cue just because this source became visible.
        if cue.age >= prank_seconds then return end
        d.started, d.elapsed = cue.started, 0
    else
        -- Unlike walking, the cue must expire even across long frames.
        d.elapsed = d.elapsed + math.max(0, seconds)
    end
    -- os.time() has whole-second precision. Catch up after a hidden source
    -- resumes without jumping forward on the first clock tick.
    d.elapsed = math.max(d.elapsed, cue.age - 1)
    if d.elapsed < prank_seconds then return d.elapsed / prank_seconds end
end

function source.video_tick(d, seconds)
    local s = state
    if not s then release() return end
    if revision ~= s.rev then
        release()
        obs.obs_enter_graphics()
        sheet = obs.gs_texture_create_from_file(root .. "sheet.png")
        obs.obs_leave_graphics()
        if sheet then revision = s.rev end
    end
    if not sheet then return end
    local dt = clamp(seconds, 0, 0.10)
    local scale = height / 1080
    local span = width * (d.right - d.left)
    local h = math.min(d.size * scale, height * 0.90, width * 0.90 * s.h / s.w)
    if span > 0 then h = math.min(h, span * 0.90 * s.h / s.w) end
    local w = h * s.w / s.h
    local margin = math.min((width - w) / 2, h * 0.05)
    local edge = w / 2 + margin
    local lo, hi = d.left * width + edge, d.right * width - edge
    local center = clamp((d.left + d.right) * width / 2, edge, width - edge)
    if hi < lo then lo, hi = center, center end
    d.x = clamp(d.x or center, lo, hi)
    if not d.roam then d.x = center end
    local progress = prank_progress(d, s.prank, seconds)
    local walk = not progress and d.roam and hi > lo and not s.busy and d.rest <= 0
    if walk then
        d.x = clamp(d.x + d.dir * d.speed * scale * dt, lo, hi)
        d.stride = d.stride + dt
        if d.x <= lo or d.x >= hi then
            d.dir, d.rest = -d.dir, 2 + math.random() * 4
        end
    elseif not progress and not s.busy then
        d.rest = math.max(0, d.rest - dt)
    end
    local pose = (progress and s.prank.pose) or (s.busy and s.pose) or (walk and s.walk) or s.idle
    if not progress then
        if d.progress or d.row ~= pose.row or d.rev ~= s.rev then d.time = 0 end
        d.time = d.time + dt
    end
    d.progress, d.kind = progress, progress and s.prank.kind
    d.rev, d.row = s.rev, pose.row
    local frame = math.floor((progress and d.elapsed or d.time) * pose.fps)
    d.col = pose.repeatable and frame % pose.count or math.min(frame, pose.count - 1)
    d.flip = walk and s.walk and d.dir < 0 and obs.GS_FLIP_U or 0
    local phase = d.stride * 2 * math.pi / 0.52
    local bounce = walk and not s.walk
    d.tilt = bounce and math.sin(phase) * 0.055 or 0
    d.h = h
    local pad = math.min((height - h) / 2, w * 0.035)
    local foot = clamp(height * (1 - d.bottom), h + pad, height - pad)
    d.y = math.max(h + pad, foot - (bounce and math.abs(math.cos(phase)) * h * 0.035 or 0))
end

local function draw_actor(d, s, effect, x, y, h, tilt, flip)
    obs.gs_matrix_push()
    obs.gs_matrix_translate3f(x, y, 0)
    obs.gs_matrix_rotaa4f(0, 0, 1, tilt)
    obs.gs_matrix_scale3f(h / s.h, h / s.h, 1)
    obs.gs_matrix_translate3f(-s.w / 2, -s.h / 2, 0)
    while obs.gs_effect_loop(effect, "Draw") do
        obs.gs_effect_set_texture(obs.gs_effect_get_param_by_name(effect, "image"), sheet)
        obs.gs_draw_sprite_subregion(sheet, flip, d.col * s.w, d.row * s.h, s.w, s.h)
    end
    obs.gs_matrix_pop()
end

local function ease(t)
    t = clamp(t, 0, 1)
    return t * t * (3 - 2 * t)
end

-- All positions are draw-only. The real walk position, direction and rest
-- timer stay parked until the next normal frame, including on manual stop.
local function draw_prank(d, s, effect)
    local t, h, w = d.progress, d.h, d.h * s.w / s.h
    local x, y = d.x, d.y - h / 2
    local left, right = d.left * width, d.right * width
    if left == right then left, right = x - w / 2, x + w / 2 end
    local span = right - left
    local function actor(cx, cy, zoom, angle, mirror)
        if zoom <= 0 then return end
        -- Fit the rotated rectangle, including tall and wide custom sprites.
        local c, sn = math.abs(math.cos(angle)), math.abs(math.sin(angle))
        local rw, rh = w * c + h * sn, h * c + w * sn
        zoom = math.min(zoom, span / rw, height / rh)
        local rx, ry = rw * zoom / 2, rh * zoom / 2
        draw_actor(d, s, effect, clamp(cx, left + rx, right - rx),
            clamp(cy, ry, height - ry), h * zoom, angle, mirror and obs.GS_FLIP_U or 0)
    end

    if d.kind == "trio" then
        -- Two small doubles peel off and hop in a staggered wave.
        local split = ease(t / 0.21) * ease((1 - t) / 0.21)
        local size = math.min(0.84, span / (3.5 * w))
        local step = 1.2 * size * w
        local inset = step + size * w / 2
        local center = x + (clamp(x, left + inset, right - inset) - x) * split
        local function hop(side)
            local phase = (t * 3 - side * 0.17) * 2 * math.pi
            local zoom = size * split + (side == 0 and 1 - split or 0)
            local lift = (1 - math.cos(phase)) ^ 2 * 0.12 * h * size * split
            actor(center + side * step * split, d.y - h * zoom / 2 - lift,
                zoom, math.sin(phase) * 0.14 * split, side == 1)
        end
        hop(-1)
        hop(1)
        hop(0)
    elseif d.kind == "teleport" then
        -- Shrink away, pop up across the range, then sneak back home.
        local away = t >= 0.23 and t < 0.73
        local zoom = ease(math.min(math.abs(t - 0.23), math.abs(t - 0.73)) / 0.17)
        local far = x <= (left + right) / 2 and right - w / 2 or left + w / 2
        local jump = math.sin(math.pi * clamp((t - 0.38) / 0.22, 0, 1)) ^ 2
        local offset = (y > height / 2 and -1 or 1) * h * (0.6 + jump * 0.65)
        actor(away and far or x, away and y + offset or y, zoom, (1 - zoom) * 0.6, away)
    elseif d.kind == "flip" then
        -- Hang upside down at the top, bob twice and turn upright again.
        local up, down = ease(t / 0.26), ease((t - 0.74) / 0.26)
        local hang = up - down
        local bob = math.sin((t - 0.26) * math.pi / 0.24) ^ 2
        actor(x, y + (h * (0.5 + 0.42 * bob) - y) * hang, 1, math.pi * (up + down), false)
    end
end

function source.video_render(d)
    local s = state
    if not s or not sheet or d.rev ~= s.rev or revision ~= s.rev then return end
    if (d.col + 1) * s.w > obs.gs_texture_get_width(sheet)
        or (d.row + 1) * s.h > obs.gs_texture_get_height(sheet) then return end
    local effect = obs.obs_get_base_effect(obs.OBS_EFFECT_DEFAULT)
    obs.gs_blend_state_push()
    obs.gs_reset_blend_state()
    if d.progress then
        draw_prank(d, s, effect)
    else
        draw_actor(d, s, effect, d.x, d.y - d.h / 2, d.h, d.tilt, d.flip)
    end
    obs.gs_blend_state_pop()
end

obs.obs_register_source(source)
