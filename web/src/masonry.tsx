import { Children, useLayoutEffect, useRef, type ReactNode } from "react";

/** Natural-height cards; observers only change layout, never remount forms. */
export function Masonry({
  children,
  className = "",
}: {
  children: ReactNode;
  className?: string;
}) {
  const root = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = root.current;
    if (!element) return;
    const measure = (item: HTMLElement) => {
      const span = Math.max(1, Math.ceil(item.getBoundingClientRect().height));
      const value = `span ${span}`;
      if (item.style.gridRowEnd !== value) item.style.gridRowEnd = value;
    };
    const observer = new ResizeObserver((entries) => {
      for (const entry of entries) measure(entry.target as HTMLElement);
    });
    for (const child of element.children) {
      measure(child as HTMLElement);
      observer.observe(child);
    }
    return () => observer.disconnect();
  }, []);
  return (
    <div ref={root} className={`security-grid masonry-grid ${className}`}>
      {Children.toArray(children).map((child, index) => (
        <div className="masonry-item" key={index}>
          {child}
        </div>
      ))}
    </div>
  );
}
