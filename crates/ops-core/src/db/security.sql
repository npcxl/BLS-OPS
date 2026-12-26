CREATE TABLE IF NOT EXISTS security_watch (
    id TEXT PRIMARY KEY, server_id TEXT NOT NULL, binding TEXT NOT NULL,
    source TEXT NOT NULL, path TEXT NOT NULL, enabled INTEGER NOT NULL,
    threshold INTEGER NOT NULL, ai TEXT NOT NULL, mail INTEGER NOT NULL,
    revision TEXT NOT NULL, cursor TEXT NOT NULL DEFAULT '{}', last_read INTEGER NOT NULL DEFAULT 0,
    last_event INTEGER NOT NULL DEFAULT 0, issue TEXT NOT NULL DEFAULT '', last_attempt INTEGER NOT NULL DEFAULT 0,
    UNIQUE(server_id,path)
);
CREATE TABLE IF NOT EXISTS security_incident (
    id TEXT PRIMARY KEY, watch_id TEXT NOT NULL, server_id TEXT NOT NULL,
    signal TEXT NOT NULL, address TEXT NOT NULL, basis TEXT NOT NULL, site TEXT NOT NULL, route TEXT NOT NULL,
    first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL, count INTEGER NOT NULL,
    severity INTEGER NOT NULL, status TEXT NOT NULL, muted_until INTEGER NOT NULL DEFAULT 0,
    evidence TEXT NOT NULL, assessment TEXT NOT NULL DEFAULT '', ai_state TEXT NOT NULL DEFAULT '',
    ai_at INTEGER NOT NULL DEFAULT 0, baseline INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS security_group ON security_incident(watch_id,signal,site,route,address,last_seen);
CREATE INDEX IF NOT EXISTS security_recent ON security_incident(last_seen);
CREATE INDEX IF NOT EXISTS security_history ON security_incident(watch_id,signal,site,route,last_seen);
CREATE INDEX IF NOT EXISTS security_ai_queue ON security_incident(ai_state,severity,last_seen);
CREATE TABLE IF NOT EXISTS security_mail (
    id INTEGER PRIMARY KEY CHECK(id=1), config TEXT NOT NULL, credential TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS security_outbox (
    id TEXT PRIMARY KEY, incident_id TEXT NOT NULL, phase TEXT NOT NULL, state TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0, next_at INTEGER NOT NULL, reason TEXT NOT NULL DEFAULT '',
    destination TEXT NOT NULL, UNIQUE(incident_id,phase)
);
CREATE INDEX IF NOT EXISTS security_outbox_due ON security_outbox(state,next_at);
CREATE TABLE IF NOT EXISTS security_audit (
    id INTEGER PRIMARY KEY, server_id TEXT NOT NULL, at INTEGER NOT NULL, action TEXT NOT NULL, detail TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS security_review_budget ON security_audit(server_id,action,at);
