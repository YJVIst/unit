-- port remains the server listener. NULL uses that same port in client profiles.
ALTER TABLE nodes ADD COLUMN relay_port integer CHECK (relay_port BETWEEN 1 AND 65535);
