-- Retain icon and subscription settings when retiring the alternate theme.
UPDATE operation_settings
SET config = jsonb_set(config, '{theme}', '"default"'::jsonb), version = version + 1
WHERE config->>'theme' = 'sketch';
