ALTER TABLE coupons DROP CONSTRAINT coupons_kind_check;
ALTER TABLE coupons ADD CONSTRAINT coupons_kind_check CHECK(kind IN ('first_month','recurring','renewal','renewal_recurring'));
ALTER TABLE orders ADD COLUMN coupon_uses_slot BOOLEAN NOT NULL DEFAULT false,
 ADD COLUMN coupon_kind TEXT CHECK(coupon_kind IN ('first_month','recurring','renewal','renewal_recurring'));
UPDATE orders o SET coupon_uses_slot=(o.kind<>'renew'),coupon_kind=c.kind FROM coupons c WHERE o.coupon_id=c.id;
