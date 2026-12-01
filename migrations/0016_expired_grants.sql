CREATE INDEX grants_due_expiry ON grants(expires_at) WHERE enabled;
