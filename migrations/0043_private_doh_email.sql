-- Display email while retaining immutable namespace/user ownership in DNSDOH notes.
CREATE TRIGGER private_doh_user_email AFTER UPDATE OF email ON users
 FOR EACH ROW WHEN (OLD.email IS DISTINCT FROM NEW.email)
 EXECUTE FUNCTION private_doh_user_event();
-- Rename already-provisioned accounts in place; credentials and grants are retained.
SELECT private_doh_enqueue(user_id) FROM private_doh_users;
