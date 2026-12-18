CREATE TABLE IF NOT EXISTS notify_channel (
 id TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1,
 created INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS notify_job (
 id TEXT PRIMARY KEY, owner TEXT NOT NULL, event TEXT NOT NULL, phase TEXT NOT NULL,
 channel TEXT NOT NULL, label TEXT NOT NULL, status TEXT NOT NULL, summary TEXT NOT NULL,
 attempts INTEGER NOT NULL DEFAULT 0, due INTEGER NOT NULL, updated INTEGER NOT NULL,
 reason TEXT NOT NULL DEFAULT '', dedup TEXT NOT NULL,
 UNIQUE(event,phase,channel)
);
CREATE INDEX IF NOT EXISTS notify_due ON notify_job(status,due);
CREATE INDEX IF NOT EXISTS notify_dedupe ON notify_job(channel,dedup,updated);
CREATE INDEX IF NOT EXISTS notify_owner ON notify_job(owner,status);
INSERT OR IGNORE INTO notify_channel(id,kind,name,created)
    SELECT credential,'smtp','SMTP',0 FROM security_mail;
UPDATE security_watch SET channels=(SELECT json_array(credential) FROM security_mail)
 WHERE mail>0 AND channels='[]' AND EXISTS (SELECT 1 FROM security_mail);
