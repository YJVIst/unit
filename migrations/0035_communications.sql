ALTER TABLE servers ADD COLUMN report_queue JSONB CHECK(report_queue IS NULL OR jsonb_typeof(report_queue)='object');
