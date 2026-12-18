-- Run in log_by_lua_file only. No request modification, blocking or external I/O.
-- The native Nginx log writer serializes selected observations after this hook.
local function health_marker(signal, slot)
    local health = ngx.shared.bls_watch_health
    if not health or not health:safe_add(signal .. ":" .. slot, true, 65) then return end
    ngx.var.bls_signal = signal
    ngx.var.bls_count = "0"
    ngx.var.bls_slot = tostring(slot * 60)
    ngx.var.bls_log_event = "1"
end

local function watch()
    if ngx.is_subrequest then return end

    local v = ngx.var
    local status = tonumber(v.status) or 0
    local verdict = v.bls_waf_verdict
    local signal
    if verdict == "sqli_blocked" or verdict == "sqli_suspected"
        or verdict == "waf_blocked" then
        signal = verdict
    elseif v.limit_req_status == "REJECTED" then
        signal = "rate_limit_rejected"
    elseif status == 401 then
        signal = "authentication_required"
    elseif status == 403 then
        signal = "access_denied"
    elseif status == 429 then
        signal = "too_many_requests"
    elseif status >= 500 and status <= 599 then
        signal = "server_error"
    else
        return
    end

    -- Nginx resolves trusted proxies before this phase. Never parse client headers here.
    local ip = v.remote_addr
    if not ip or ip == "" then return end
    local slot = math.floor(ngx.time() / 60)
    local site = v.server_name or ""
    local route = v.bls_route_group or "other"
    -- Use only operator-defined, bounded labels. Do not key counters by raw URI/Host.
    if #route > 48 or not route:match("^[%w_.%-]+$") then route = "other" end
    local key = table.concat({slot, site, route, signal, ip}, "|")
    local dict = ngx.shared.bls_ip_watch
    local count, _, evicted = dict:incr(key, 1, 0, 125)
    if not count or evicted then
        return health_marker("collection_pressure", slot)
    end

    -- Emit the first observation and increasing milestones, never one mail per request.
    if count > 1 then
        local milestone = 10
        while milestone < count do milestone = milestone * 2 end
        if count ~= milestone then return end
    end
    -- Bound additional disk traffic even when every request uses a different IP.
    -- Reserve independent capacity for trusted WAF observations.
    local group = (verdict == signal) and "waf" or "http"
    local emitted = ngx.shared.bls_watch_health:incr(group .. ":" .. slot, 1, 0, 125)
    if not emitted or emitted > 1200 then
        return health_marker("collection_sampled", slot)
    end
    v.bls_signal = signal
    v.bls_count = tostring(count)
    v.bls_slot = tostring(slot * 60)
    v.bls_route_label = route
    v.bls_source_ip = ip
    v.bls_log_event = "1"
end

local ok = pcall(watch)
if not ok then
    -- Avoid error_log here: it may append the raw request and its query string.
    pcall(health_marker, "collection_error", math.floor(ngx.time() / 60))
end
