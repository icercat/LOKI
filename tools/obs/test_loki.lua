-- Standalone Lua fixture from the repository root. No OBS, PNG or live state.
assert(not obslua, "這是獨立測試，請在 OBS 載入 loki.lua。")
local source, poll, draws, cx, cy, angle
local idle = { row = 0, frames = 1, fps = 1, loop = true }
local grin = { row = 1, frames = 4, fps = 8, loop = true }
local snapshot = { revision = "fixture", idle = idle, pose = idle, updated = 100 }
local function noop() end
local function get(t, key) return t[key] end
local function extent() return 8192 end

os.time = function() return 100 end
function script_path() return "" end
package.loaded.bit = { bor = function() return 0 end }
obslua = {
    obs_register_source = function(s) source = s end,
    timer_add = function(callback) poll = callback end,
    obs_video_info = noop, obs_get_video_info = noop,
    obs_data_create_from_json_file = function() return snapshot end,
    obs_data_get_bool = get, obs_data_get_obj = get, obs_data_get_string = get,
    obs_data_get_int = get, obs_data_get_double = get, obs_data_release = noop,
    obs_enter_graphics = noop, obs_leave_graphics = noop, obs_get_base_effect = noop,
    gs_texture_create_from_file = function() return true end,
    gs_texture_get_width = extent, gs_texture_get_height = extent,
    gs_blend_state_push = noop, gs_reset_blend_state = noop, gs_blend_state_pop = noop,
    gs_matrix_push = noop, gs_matrix_pop = noop, gs_effect_loop = noop, GS_FLIP_U = 1,
    gs_matrix_translate3f = function(x, y) cx, cy = x, y end,
    gs_matrix_rotaa4f = function(x, y, z, a)
        assert(x == 0 and y == 0 and z == 1)
        angle = a
    end,
    gs_matrix_scale3f = function(scale)
        draws[#draws + 1] = { x = cx, y = cy, angle = angle, scale = scale }
    end
}
dofile("tools/obs/loki.lua")

local function check_bounds(d, actor)
    local frame = snapshot.frame
    local left, right = 0, source.get_width()
    if d.left < d.right then left, right = d.left * right, d.right * right end
    local c, s = math.cos(actor.angle), math.sin(actor.angle)
    -- Transform all four corners independently of the renderer's fit logic.
    for i = -1, 1, 2 do
        for j = -1, 1, 2 do
            local x, y = i * frame.width / 2, j * frame.height / 2
            local u = actor.x + (x * c - y * s) * actor.scale
            local v = actor.y + (x * s + y * c) * actor.scale
            assert(u >= left - 1e-6 and u <= right + 1e-6)
            assert(v >= -1e-6 and v <= source.get_height() + 1e-6)
        end
    end
end

local function play(kind, left, right, bottom, w, h)
    snapshot.frame = { width = w, height = h }
    snapshot.prank = nil
    poll()
    local d = source.create({ roam = true, size = 440, speed = 90,
        left = left, right = right, bottom = bottom })
    source.video_tick(d, 0)
    local home, rest = d.x, d.rest
    snapshot.prank = { kind = kind, started = 100, pose = grin }
    for i = 0, 63 do
        poll() -- A fresh snapshot with the same cue must not restart playback.
        source.video_tick(d, i == 0 and 0 or 1 / 16)
        assert(d.row == grin.row and d.x == home and d.rest == rest)
        draws = {}
        source.video_render(d)
        for _, actor in ipairs(draws) do check_bounds(d, actor) end
        if i == 32 then
            assert(#draws == (kind == "trio" and 3 or 1))
            if kind == "flip" then assert(math.abs(draws[1].angle - math.pi) < 1e-6) end
            if kind == "teleport" then assert(draws[1].x ~= home or draws[1].y ~= d.y - d.h / 2) end
        end
    end
    source.video_tick(d, 1 / 16)
    assert(not d.progress and d.row == idle.row and d.x == home)
end

snapshot.frame = { width = 128, height = 128 }
script_load()
for _, kind in ipairs({ "trio", "teleport", "flip" }) do
    play(kind, 3, 97, 2, 128, 128)
    play(kind, 49, 51, 100, 64, 256)
    play(kind, 100, 100, 0, 512, 64)
end

local d = source.create({ roam = false, size = 148, speed = 90, left = 3, right = 97, bottom = 2 })
for _, started in ipairs({ 10, 96, 101, 100 }) do
    snapshot.prank = { kind = "flip", started = started, pose = grin }
    poll()
    source.video_tick(d, 0)
    assert((d.progress ~= nil) == (started == 100))
end
snapshot.prank = nil
poll()
source.video_tick(d, 0)
assert(not d.progress and d.row == idle.row)
