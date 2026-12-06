-- Host API double, not a desktop test. Run in desktop/plugin with lua.
local unit = "wallpaper-studio-bind.service"
local outputs, enabled, calls, errors, yielded = {}, {}, {}, {}, {}
local project, running, old, startOK = false, false, 'inactive', true
local pending
local state = {}
noctalia = {
    state = {
        get = function(k) return state[k] end,
        set = function(k, names)
            state[k] = {}; for n in pairs(names) do state[k][n] = true end
        end,
    },
    outputs = function() return outputs end,
    getSetting = function(key) assert(key == 'plugins.enabled'); return enabled end,
    getenv = function(_) return '/config' end,
    fileExists = function(p) assert(p == '/config/wallpaper.studio.bind/active.json'); return project end,
    notifyError = function(_, msg) table.insert(errors, msg) end,
    setWallpaperEnabled = function(n, on) yielded[n] = not on or nil end,
    setUpdateInterval = function(_) end,
    runAsync = function(argv, callback)
        assert(argv[1] == 'systemctl' and argv[2] == '--user')
        local action, service = argv[3], argv[4]
        table.insert(calls, action .. ' ' .. service)
        local status, out = 0, ''
        if service ~= unit then
            assert(action == 'is-active' and service == 'wl-svg-bg.service')
            out = old
            status = old == 'active' and 0 or 3
        elseif action == 'is-active' then status = running and 0 or 3
        elseif action == 'start' then running = startOK; status = startOK and 0 or 1
        elseif action == 'stop' then
            if callback then assert(not next(yielded)) end -- live Stop releases first
            running = false
        else error(action) end
        if callback then
            local result = {exitCode=status, stdout=out, stderr='test diagnostic'}
            if pending and action == 'start' then pending = function() callback(result) end
            else callback(result) end
        end
        return true
    end,
}
dofile('service.luau')
onIpc('apply'); assert(not running and not next(yielded) and #errors == 1)
project = true
enabled = {'theta/wl-svg-bg'}; onIpc('apply'); assert(not running and #errors == 2)
enabled = {}; old = 'active'; onIpc('apply'); assert(not running and #errors == 3)
old = ''; onIpc('apply'); assert(not running and #errors == 4) -- unreachable manager
old = 'inactive'; startOK = false; onIpc('apply'); assert(not running and #errors == 5)
startOK = true; onIpc('apply'); assert(running and not next(yielded))
outputs = {{name='DP-1'}}; onOutputsChanged(); assert(yielded['DP-1'])
onIpc('apply'); assert(running and yielded['DP-1'])
outputs = {}; onOutputsChanged()
-- Script reload is not a host restart: Noctalia still remembers the sleeping DP-1.
dofile('service.luau'); assert(yielded['DP-1'])
onIpc('stop'); assert(not running)
outputs = {{name='DP-1'}}; onOutputsChanged(); assert(not yielded['DP-1'])
outputs = {{name='HDMI-A-1'}}; onOutputsChanged(); assert(not next(yielded))
pending = true; onIpc('apply'); onIpc('stop'); pending(); assert(not next(yielded))
pending = nil; onIpc('apply'); assert(yielded['HDMI-A-1'])
running = false; update(); assert(not next(yielded))
for _,reason in ipairs({'disable', 'uninstall'}) do
    onIpc('apply'); assert(running and yielded['HDMI-A-1']); local n = #calls
    onExit(0, reason); assert(#calls == n+1 and calls[#calls] == 'stop '..unit)
    assert(not running and yielded['HDMI-A-1']) -- detached stop, NOT a live release
    yielded = {}; state = {}; dofile('service.luau') -- a fresh host clears its managed set
end
onIpc('apply'); old = 'active'; update(); assert(not running and not next(yielded))
running = true; dofile('service.luau'); assert(not running and not next(yielded))
print('takeover: empty, conflict, failed start, hotplug, stop asleep, stale callback, unit loss, disable/uninstall OK (host double)')
