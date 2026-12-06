-- A service is a singleton. Noctalia dispatches `all apply` as onIpc("apply", "").
local unit = "wallpaper-studio-bind.service"
-- Match the lifetime of Noctalia's yielded outputs, not the current script VM.
local owned = noctalia.state.get("ownedConnectors") or {}
local active = false
local generation = 0

local function release()
    active = false
    for name in pairs(owned) do
        noctalia.setWallpaperEnabled(name, true)
    end
    owned = {}
    noctalia.state.set("ownedConnectors", owned)
end

local function report(message)
    noctalia.notifyError("Reactive wallpaper", message)
end

function onOutputsChanged()
    if active then
        for _, output in ipairs(noctalia.outputs()) do
            if not owned[output.name] then
                noctalia.setWallpaperEnabled(output.name, false)
                owned[output.name] = true
                noctalia.state.set("ownedConnectors", owned)
            end
        end
    end
end

local function ctl(verb, target, callback)
    local ticket = generation
    local ok = noctalia.runAsync({"systemctl", "--user", verb, target}, function(r)
        if ticket == generation then callback(r) end
    end, 45000)
    if not ok then
        release()
        report("Could not run systemctl --user " .. verb .. " " .. target)
    end
end

local function stop()
    release() -- also release connectors that have since gone to sleep
    ctl("stop", unit, function(r)
        if r.exitCode ~= 0 then report("Stop failed: " .. r.stderr) end
    end)
end

local function whenAvailable(action)
    for _, id in ipairs(noctalia.getSetting("plugins.enabled") or {}) do
        if id == "theta/wl-svg-bg" then
            stop()
            report("Stop and disable theta/wl-svg-bg first.")
            return
        end
    end
    ctl("is-active", "wl-svg-bg.service", function(old)
        -- Unknown unit is inactive; a failed bus connection is NOT inactive.
        local state = old.stdout:match("^%s*(%S+)%s*$")
        local idle = state == "inactive" or state == "failed" or state == "unknown"
        if not idle or (old.exitCode ~= 3 and old.exitCode ~= 4) then
            stop()
            report("Cannot take over: wl-svg-bg.service is " .. (state or old.stderr))
            return
        end
        action()
    end)
end

local function apply()
    local dir = noctalia.getenv("XDG_CONFIG_HOME") or ""
    if dir:sub(1, 1) ~= "/" then dir = noctalia.expandPath("~/.config") end
    if not noctalia.fileExists(dir .. "/wallpaper.studio.bind/active.json") then
        stop()
        report("No applied project. Apply a Design in wallpaper.studio.ui first.")
        return
    end
    whenAvailable(function()
        ctl("start", unit, function(r)
            if r.exitCode ~= 0 then
                stop()
                report("Start failed: " .. r.stderr)
                return
            end
            active = true
            onOutputsChanged()
        end)
    end)
end

function onIpc(event)
    if event == "apply" or event == "stop" then
        generation = generation + 1 -- a late start callback must not reclaim after Stop
        if event == "apply" then apply() else stop() end
    end
end

-- Adopt a running unit after shell reload. A stopped one stays stopped.
ctl("is-active", unit, function(r)
    if r.exitCode == 0 then apply() elseif next(owned) then release() end
end)

noctalia.setUpdateInterval(5000)
function update()
    if not active then return end
    whenAvailable(function()
        ctl("is-active", unit, function(r)
            if r.exitCode ~= 0 then
                release()
                report("Playback ended. Check journalctl --user -u " .. unit)
            end
        end)
    end)
end

function onExit(_, reason)
    if reason == "disable" or reason == "uninstall" then
        -- Host discards queued wallpaper effects here. Use live Stop FIRST.
        noctalia.runAsync({"systemctl", "--user", "stop", unit})
    end
end
