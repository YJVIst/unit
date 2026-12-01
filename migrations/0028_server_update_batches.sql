CREATE TABLE server_update_batches (
 id UUID PRIMARY KEY,
 actor_id BIGINT NOT NULL REFERENCES users(id),
 version TEXT NOT NULL,
 components JSONB NOT NULL,
 created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
ALTER TABLE server_updates ADD COLUMN batch_id UUID REFERENCES server_update_batches(id);
CREATE INDEX server_updates_batch ON server_updates(batch_id,state) WHERE batch_id IS NOT NULL;
CREATE TABLE server_update_batch_items (
 batch_id UUID NOT NULL REFERENCES server_update_batches(id),
 server_id BIGINT NOT NULL REFERENCES servers(id),
 server_name TEXT NOT NULL,
 job_id UUID REFERENCES server_updates(id),
 reason TEXT NOT NULL,
 PRIMARY KEY(batch_id,server_id)
);
