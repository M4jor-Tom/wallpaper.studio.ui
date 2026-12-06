-- Host API double, not a desktop test. Run in desktop/plugin with lua.
local unit = "wallpaper-studio-bind.service"
local outputs, enabled, calls, errors, yielded = {}, {}, {}, {}, {}
local project, running, old, startOK = false, false, 'inactive', true
local claims, stopOK = 0, true
local pending, unitState, probeError
local holdCompetitorProbe = false
local vm = 0
local function reload()
    vm = vm + 1 -- outstanding workers survive, callbacks into their old VM do not
    dofile('service.luau')
end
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
    setWallpaperEnabled = function(n, on)
        if not on then claims = claims + 1 end
        yielded[n] = not on or nil
    end,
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
            if holdCompetitorProbe then return true end -- VM reload discards this callback
            out = old
            status = old == 'active' and 0 or 3
        elseif action == 'is-active' then
            if probeError == 'launch' then return false end
            out = unitState or (running and 'active' or 'inactive'); status = out == 'active' and 0 or 3
            if probeError == 'bus' then out, status = '', 1 end
        elseif action == 'start' or action == 'stop' then
            if action == 'stop' and callback then assert(not next(yielded)) end -- live Stop releases first
            local ticket = vm
            local locked = not pending or #pending == 0
            local function finish()
                if locked or wanted == action then
                    if action == 'start' then
                        running = startOK; status = startOK and 0 or 1
                    elseif stopOK then running = false else status = 1 end
                end
                if callback and ticket == vm then
                    callback({exitCode=status, stdout='', stderr='test diagnostic'})
                end
            end
            if pending then
                -- The first worker already holds the unit-command lock. Later
                -- workers must check the latest intent after acquiring it.
                table.insert(pending, finish)
            else finish() end
            return true
        else error(action) end
        if callback then
            callback({exitCode=status, stdout=out, stderr='test diagnostic'})
        end
        return true
    end,
}
reload()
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
reload(); assert(yielded['DP-1'])
onIpc('stop'); assert(not running)
outputs = {{name='DP-1'}}; onOutputsChanged(); assert(not yielded['DP-1'])
outputs = {{name='HDMI-A-1'}}; onOutputsChanged(); assert(not next(yielded))
pending = {}; onIpc('apply'); onIpc('stop'); assert(not next(yielded))
for _, finish in ipairs(pending) do finish() end; pending = nil
assert(not running and not next(yielded), 'Stop lost to delayed start operation')
-- The old renderer can start between preflight and READY=1.
local before = claims
pending = {}; onIpc('apply'); old = 'active'; local ready = pending[1]; pending = nil; ready()
assert(claims == before and not running and calls[#calls] == 'stop '..unit,
       'readiness conflict must stop only bind without yielding')
old = 'inactive'; onIpc('apply'); assert(yielded['HDMI-A-1'])

-- A stop that released outputs but did not stop the unit must survive VM reload.
stopOK = false; onIpc('stop'); assert(running and not next(yielded))
stopOK = true; before = claims; reload()
assert(not running and not wanted and claims == before and calls[#calls] == 'stop '..unit,
       'reload must retry failed Stop, not adopt the still-running unit')
onIpc('apply'); assert(yielded['HDMI-A-1'])
running = false; update(); assert(not next(yielded))
-- A fresh VM saw Type=notify starting, not ready. Follow it through both outcomes.
unitState = 'activating'; reload(); assert(not next(yielded))
unitState = nil; running = true; update(); assert(yielded['HDMI-A-1'], 'ready after reload but not adopted')
onIpc('stop'); unitState = 'activating'; reload()
local count = #errors; unitState = 'failed'; update(); assert(not next(yielded) and #errors == count+1)
unitState = nil
for _,reason in ipairs({'disable', 'uninstall'}) do
    onIpc('apply'); assert(running and yielded['HDMI-A-1']); local n = #calls
    onExit(0, reason); assert(#calls == n+1 and calls[#calls] == 'stop '..unit)
    assert(not running and yielded['HDMI-A-1']) -- detached stop, NOT a live release
    yielded = {}; state = {}; reload() -- a fresh host clears its managed set
end
onIpc('apply'); old = 'active'; update(); assert(not running and not next(yielded))
running = true; reload(); assert(not running and not next(yielded))
old = 'inactive'

-- Stop holds the manager lock. Apply queued a start but its VM will never see READY.
for _, competitor in ipairs({'inactive', 'active'}) do
    onIpc('apply'); assert(running and yielded['HDMI-A-1'])
    pending = {}; onIpc('stop'); unitState = 'deactivating'; before = claims
    onIpc('apply'); assert(wanted == 'start' and #pending == 2)
    reload(); update(); assert(claims == before and not next(yielded))
    old = competitor -- after preflight, before the queued start is ready
    pending[1](); unitState = 'activating'; update(); onOutputsChanged()
    assert(not running and claims == before)
    local starts = pending; pending = nil; unitState = nil
    for i = 2, #starts do starts[i]() end; update()
    if competitor == 'inactive' then
        assert(running and yielded['HDMI-A-1'] and not wanted, 'queued Apply lost across reload during Stop')
    else
        assert(not running and claims == before, 'post-READY conflict must not yield')
    end
    old = 'inactive'
end

-- Apply was dispatched during Stop, but its VM never finished preflight.
onIpc('apply'); pending = {}; onIpc('stop'); before = claims
holdCompetitorProbe = true; onIpc('apply'); assert(#pending == 1 and claims == before)
local preflightIntent = wanted
local priorCalls = #calls
holdCompetitorProbe = false; reload()
assert(calls[priorCalls + 1] == 'is-active wl-svg-bg.service', 'reload lost Apply during preflight')
assert(preflightIntent == 'apply' and wanted == 'start' and #pending == 2 and claims == before)
pending[1](); assert(not running and not next(yielded))
local resumed = pending[2]; pending = nil; resumed()
assert(running and yielded['HDMI-A-1'] and not wanted)

-- A negative probe is not necessarily a dead unit, during adoption or monitoring.
for _, fail in ipairs({'launch', 'bus'}) do
    for _, duringReload in ipairs({false, true}) do
        onIpc('apply'); assert(running and yielded['HDMI-A-1'])
        probeError = fail; stopOK = false; if duringReload then reload() else update() end
        assert(running and wanted == 'stop' and not next(yielded), fail .. ': unknown status lost control of live unit')
        probeError = nil; stopOK = true; reload(); assert(not running and not wanted)
    end
end
for _, ended in ipairs({'inactive', 'failed'}) do
    onIpc('apply'); running = false; unitState = ended; update()
    assert(not next(yielded) and calls[#calls] == 'is-active '..unit, ended .. ' must release without a redundant stop')
    unitState = nil
end
print('takeover: ownership, ordered commands across reload, readiness/conflict, known loss and uncertain probes OK (host double)')
