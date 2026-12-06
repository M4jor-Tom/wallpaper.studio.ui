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

local function recordIntent(verb)
    if not intent or not noctalia.writeFile(intent, verb) then
        release()
        report("Could not record playback " .. verb .. " under XDG_RUNTIME_DIR")
        return false
    end
    return true
end

-- unit-command orders authorized manager operations under a per-user lock.
local function changeUnit(verb, callback)
    if not recordIntent(verb) then return end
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

local function stop()
    generation = generation + 1 -- also invalidate an old watchdog/adoption probe
    adopting = false
    release() -- also release connectors that have since gone to sleep
    changeUnit("stop", function(r)
        if r.exitCode ~= 0 then report("Stop failed: " .. r.stderr) end
    end)
end

-- Only deliver confirmed states. A missing competitor is safe; an
-- uninspectable manager (including a probe that never ran) is not.
local function inspect(target, callback)
    local ticket = generation
    if not noctalia.runAsync({"systemctl", "--user", "is-active", target}, function(r)
        if ticket ~= generation then return end
        local state = r.stdout:match("^%s*(%S+)%s*$")
        local ended = state == "inactive" or state == "failed"
        local idleCompetitor = target ~= unit and (ended or state == "unknown")
        if (r.exitCode == 0 and state == "active")
            or (r.exitCode == 3 and (ended or state == "activating"))
            or (idleCompetitor and (r.exitCode == 3 or r.exitCode == 4)) then
            callback(state)
        else
            stop()
            report("Cannot confirm state of " .. target .. ": " .. (state or r.stderr))
        end
    end) then
        stop()
        report("Could not inspect " .. target)
    end
end

local function whenAvailable(action)
    for _, id in ipairs(noctalia.getSetting("plugins.enabled") or {}) do
        if id == "theta/wl-svg-bg" then
            stop()
            report("Stop and disable theta/wl-svg-bg first.")
            return
        end
    end
    inspect("wl-svg-bg.service", function(state)
        if state == "active" or state == "activating" then
            stop()
            report("Cannot take over: wl-svg-bg.service is " .. state)
            return
        end
        action()
    end)
end

function onOutputsChanged()
    -- Readiness and hotplug can both arrive long after Apply's preflight.
    if active then whenAvailable(claimOutputs) end
end

local function apply()
    active = false -- no new claims until this start completes
    generation = generation + 1
    adopting = false
    local dir = noctalia.getenv("XDG_CONFIG_HOME") or ""
    if dir:sub(1, 1) ~= "/" then dir = noctalia.expandPath("~/.config") end
    if not noctalia.fileExists(dir .. "/wallpaper.studio.bind/active.json") then
        stop()
        report("No applied project. Apply a Design in wallpaper.studio.ui first.")
        return
    end
    -- Persist the request before async preflight without authorizing a start.
    if not recordIntent("apply") then return end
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

local function reconcile()
    inspect(unit, function(state)
        if state == "active" then
            if active then onOutputsChanged() else apply() end
        elseif state == "activating" then
            release()
            adopting = true -- poll until ready; never claim during startup
        else -- confirmed inactive or failed
            if active or adopting then
                report("Playback ended. Check journalctl --user -u " .. unit)
            end
            generation = generation + 1 -- discard any older in-flight observations
            adopting = false
            release()
        end
    end)
end

-- A worker may still be queued behind the opposite operation. Replay the
-- unacknowledged intent under the same lock, not the manager's interim state.
local pending = intent and noctalia.readFile(intent)
if pending == "apply" or pending == "start" then
    apply()
elseif pending == "stop" then
    stop()
else
    reconcile()
end

noctalia.setUpdateInterval(5000)
function update()
    if active or adopting then reconcile() end
end

function onExit(_, reason)
    if reason == "disable" or reason == "uninstall" then
        -- Host discards queued wallpaper effects here. Use live Stop FIRST.
        changeUnit("stop")
    end
end
