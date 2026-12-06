-- A service is a singleton. Noctalia dispatches `all apply` as onIpc("apply", "").
local unit = "wallpaper-studio-bind.service"
-- Match the lifetime of Noctalia's yielded outputs, not the current script VM.
local owned = noctalia.state.get("ownedConnectors") or {}
local active = false
local generation = 0
local adopting = false
local runtime = noctalia.getenv("XDG_RUNTIME_DIR")
local intent = runtime and runtime:sub(1, 1) == "/" and runtime .. "/wallpaper-studio-bind.intent"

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

local function claimOutputs()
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

-- Record the requested mutation *before* scheduling its worker. unit-command
-- orders manager operations under a per-user lock, including across VM reloads.
local function changeUnit(verb, callback)
    if not intent or not noctalia.writeFile(intent, verb) then
        release()
        report("Could not record playback " .. verb .. " under XDG_RUNTIME_DIR")
        return
    end
    local argv = {noctalia.pluginDir() .. "/unit-command", intent, verb}
    local ticket = generation
    local done = callback and function(r)
        if ticket == generation then
            if r.exitCode == 0 then noctalia.removeFile(intent) end
            callback(r)
        end
    end
    if not noctalia.runAsync(argv, done, 45000) then
        release()
        report("Could not run playback " .. verb)
    end
end

local function inspect(target, callback)
    local ticket = generation
    local ok = noctalia.runAsync({"systemctl", "--user", "is-active", target}, function(r)
        if ticket == generation then callback(r) end
    end)
    if not ok then
        release()
        report("Could not inspect " .. target)
    end
    return ok
end

local function stop()
    generation = generation + 1 -- also invalidate an old watchdog/adoption probe
    adopting = false
    release() -- also release connectors that have since gone to sleep
    changeUnit("stop", function(r)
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
    local inspecting = inspect("wl-svg-bg.service", function(old)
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
    if not inspecting then stop() end
end

function onOutputsChanged()
    -- Readiness and hotplug can both arrive long after Apply's preflight.
    if active then whenAvailable(claimOutputs) end
end

local function apply()
    generation = generation + 1
    adopting = false
    local dir = noctalia.getenv("XDG_CONFIG_HOME") or ""
    if dir:sub(1, 1) ~= "/" then dir = noctalia.expandPath("~/.config") end
    if not noctalia.fileExists(dir .. "/wallpaper.studio.bind/active.json") then
        stop()
        report("No applied project. Apply a Design in wallpaper.studio.ui first.")
        return
    end
    whenAvailable(function()
        changeUnit("start", function(r)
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
    if event == "apply" then
        apply()
    elseif event == "stop" then
        stop()
    end
end

-- A reload can interrupt the wait for Type=notify readiness. Do not claim
-- outputs in "activating", and do not mistake it for a stopped service.
local function adopt()
    local pending = intent and noctalia.readFile(intent)
    if pending == "stop" then stop(); return end
    inspect(unit, function(r)
        local state = r.stdout:match("%S+")
        if state == "activating" then
            adopting = true
            return
        end
        if r.exitCode == 0 or (not adopting and state == "inactive" and pending == "start") then
            -- Also covers a start worker that hasn't reached the manager yet.
            apply()
        else
            if adopting or (state == "failed" and pending == "start") then
                stop()
                report("Playback did not become ready. Check journalctl --user -u " .. unit)
            elseif next(owned) then
                release()
            end
        end
        adopting = false
    end)
end
adopt()

noctalia.setUpdateInterval(5000)
function update()
    if adopting then adopt(); return end
    if not active then return end
    whenAvailable(function()
        inspect(unit, function(r)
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
        changeUnit("stop")
    end
end
