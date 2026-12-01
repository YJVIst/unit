-- Preserve existing protection; a new installation starts with Turnstile disabled.
UPDATE security_settings SET config=config||jsonb_build_object('turnstile_enabled',COALESCE((config->>'turnstile_login')::boolean,false) OR COALESCE((config->>'turnstile_register')::boolean,false)),version=version+1 WHERE NOT config ? 'turnstile_enabled';
