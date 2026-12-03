export const planCycles: Record<string, string> = {
  monthly: "月付",
  quarterly: "季付",
  half_yearly: "半年付",
  yearly: "年付",
  one_time: "一次性",
  reset: "重置流量",
};

type Prices = Record<string, number | null>;

export function purchaseCycles(prices: Prices) {
  return Object.keys(planCycles).filter(
    (key) => key !== "reset" && prices[key] != null,
  );
}

export function oneTimeOnly(prices: Prices) {
  return prices.one_time != null && purchaseCycles(prices).length === 1;
}

export function storePrices(
  prices: Prices,
  planId: number,
  grant?: { plan_id: number; one_time: boolean } | null,
  renewalsPaused = false,
) {
  const current = planId === grant?.plan_id;
  return Object.fromEntries(
    Object.entries(prices).filter(
      ([cycle, price]) =>
        price != null &&
        (cycle !== "reset" || current) &&
        !(current && renewalsPaused && !grant?.one_time && cycle !== "reset" && cycle !== "one_time") &&
        !(cycle === "one_time" && current && grant?.one_time),
    ),
  );
}
