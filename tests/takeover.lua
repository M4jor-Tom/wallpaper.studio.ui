-- Host API double, not a desktop test. Run in desktop/plugin with lua.
local unit = "wallpaper-studio-bind.service"
local outputs, enabled, calls, errors, yielded = {}, {}, {}, {}, {}
local project, running, old, startOK = false, false, 'inactive', true
local pending, unitState
local state, wanted = {}, nil
noctalia = {
    state = {
        get = function(k) return state[k] end,
        set = function(k, names)
            state[k] = {}; for n in pairs(names) do state[k][n] = true end
        end,
    },
    pluginDir = function() return '/plugin' end,
    readFile = function(_) return wanted end,
    writeFile = function(_, verb) wanted = verb; return true end,
    removeFile = function(_) wanted = nil; return true end,
    outputs = function() return outputs end,
    getSetting = function(key) assert(key == 'plugins.enabled'); return enabled end,
    getenv = function(_) return '/config' end,
    fileExists = function(p) assert(p == '/config/wallpaper.studio.bind/active.json'); return project end,
    notifyError = function(_, msg) table.insert(errors, msg) end,
    setWallpaperEnabled = function(n, on) yielded[n] = not on or nil end,
    setUpdateInterval = function(_) end,
    runAsync = function(argv, callback)
        local action, service
        if argv[1] == '/plugin/unit-command' then
            action, service = argv[3], unit
            assert(argv[2] == '/config/wallpaper-studio-bind.intent' and wanted == action)
        else
            assert(argv[1] == 'systemctl' and argv[2] == '--user' and argv[3] == 'is-active')
            action, service = argv[3], argv[4]
        end
        table.insert(calls, action .. ' ' .. service)
        local status, out = 0, ''
        if service ~= unit then
            assert(action == 'is-active' and service == 'wl-svg-bg.service')
            out = old
            status = old == 'active' and 0 or 3
        elseif action == 'is-active' then
            out = unitState or (running and 'active' or 'inactive'); status = out == 'active' and 0 or 3
        elseif action == 'start' then
            if pending then
                pending = function()
                    if wanted == 'start' then running = startOK end
                    callback({exitCode=startOK and 0 or 1, stdout='', stderr='delayed start'})
                end
                return true
            end
            running = startOK; status = startOK and 0 or 1
        elseif action == 'stop' then
            if callback then assert(not next(yielded)) end -- live Stop releases first
            running = false
        else error(action) end
        if callback then
            callback({exitCode=status, stdout=out, stderr='test diagnostic'})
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
pending = true; onIpc('apply'); onIpc('stop'); assert(not next(yielded)); pending()
assert(not running and not next(yielded), 'Stop lost to delayed start operation')
pending = nil; onIpc('apply'); assert(yielded['HDMI-A-1'])
running = false; update(); assert(not next(yielded))
-- A fresh VM saw Type=notify starting, not ready. Follow it through both outcomes.
unitState = 'activating'; dofile('service.luau'); assert(not next(yielded))
unitState = nil; running = true; update(); assert(yielded['HDMI-A-1'], 'ready after reload but not adopted')
onIpc('stop'); unitState = 'activating'; dofile('service.luau')
local count = #errors; unitState = 'failed'; update(); assert(not next(yielded) and #errors == count+1)
unitState = nil
for _,reason in ipairs({'disable', 'uninstall'}) do
    onIpc('apply'); assert(running and yielded['HDMI-A-1']); local n = #calls
    onExit(0, reason); assert(#calls == n+1 and calls[#calls] == 'stop '..unit)
    assert(not running and yielded['HDMI-A-1']) -- detached stop, NOT a live release
    yielded = {}; state = {}; dofile('service.luau') -- a fresh host clears its managed set
end
onIpc('apply'); old = 'active'; update(); assert(not running and not next(yielded))
running = true; dofile('service.luau'); assert(not running and not next(yielded))
print('takeover: empty, conflict, failed start, hotplug, stop asleep, delayed start/Stop, activating reload ready/failed, unit loss, disable/uninstall OK (host double)')
