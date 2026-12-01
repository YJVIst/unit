import { useState } from "react";
export const pageSizes = [20, 50, 100, 200, 500];
export function usePageSize(key: string): [number, (n: number) => void] {
  const [size, set] = useState(() => {
    try {
      const n = Number(localStorage.getItem("astriva-page-size-" + key));
      return pageSizes.includes(n) ? n : 20;
    } catch {
      return 20;
    }
  });
  return [
    size,
    (n) => {
      if (!pageSizes.includes(n)) return;
      set(n);
      try {
        localStorage.setItem("astriva-page-size-" + key, String(n));
      } catch {}
    },
  ];
}
export function PageSize({
  size,
  change,
}: {
  size: number;
  change: (n: number) => void;
}) {
  return (
    <label className="page-size">
      每页
      <select
        aria-label="每页显示数量"
        value={size}
        onChange={(e) => change(Number(e.target.value))}
      >
        {pageSizes.map((n) => (
          <option key={n} value={n}>
            {n} 条
          </option>
        ))}
      </select>
    </label>
  );
}
