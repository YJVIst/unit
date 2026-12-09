-- Store only normalized pixel data. The message and its image share one transaction.
CREATE TABLE ticket_images (
    message_id BIGINT PRIMARY KEY REFERENCES ticket_messages(id) ON DELETE CASCADE,
    content BYTEA NOT NULL CHECK (octet_length(content) BETWEEN 1 AND 2097152)
);
