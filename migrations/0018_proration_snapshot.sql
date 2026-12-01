ALTER TABLE orders ADD COLUMN proration_snapshot JSONB NOT NULL DEFAULT '{}' CHECK(jsonb_typeof(proration_snapshot)='object'), ADD COLUMN cancel_reason TEXT NOT NULL DEFAULT '';
ALTER TABLE orders ADD COLUMN requested_coupon TEXT NOT NULL DEFAULT '';
UPDATE orders o SET requested_coupon=c.code FROM coupons c WHERE o.coupon_id=c.id AND o.coupon_uses_slot;
