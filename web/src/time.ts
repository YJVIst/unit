export const TIME_ZONE = "Asia/Hong_Kong";
export const TIME_ZONE_LABEL = "HKT · UTC+8";
export function formatTime(value: string) {
  return new Intl.DateTimeFormat("zh-CN", {
    timeZone: TIME_ZONE,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hourCycle: "h23",
  }).format(new Date(value));
}
export function localTime(value: string) {
  return new Date(new Date(value).getTime() + 8 * 3600000)
    .toISOString()
    .slice(0, 16);
}
export function fromLocalTime(value: string) {
  return new Date(
    value + (value.length === 16 ? ":00" : "") + "+08:00",
  ).toISOString();
}

export function hongKongYear(value: string | Date = new Date()) {
  return new Intl.DateTimeFormat("en", {
    timeZone: TIME_ZONE,
    year: "numeric",
  }).format(new Date(value));
}
