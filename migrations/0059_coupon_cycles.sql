ALTER TABLE coupons ADD COLUMN cycles text[] NOT NULL DEFAULT '{}',
    ADD CONSTRAINT coupon_cycles_supported CHECK (
        cycles <@ ARRAY['monthly','quarterly','half_yearly','yearly','one_time']::text[]
        AND (kind = 'recurring' OR NOT ('one_time' = ANY(cycles)))
    );
