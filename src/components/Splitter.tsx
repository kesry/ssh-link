import { useCallback } from "react";

export function Splitter({
  orientation,
  value,
  min,
  max,
  invert,
  onResize,
}: {
  orientation: "vertical" | "horizontal";
  value: number;
  min: number;
  max: number;
  invert?: boolean;
  onResize: (next: number) => void;
}) {
  const onMouseDown = useCallback(
    (e: React.MouseEvent) => {
      e.preventDefault();
      const start = orientation === "vertical" ? e.clientX : e.clientY;
      const startVal = value;
      const move = (ev: MouseEvent) => {
        const cur = orientation === "vertical" ? ev.clientX : ev.clientY;
        let delta = cur - start;
        if (invert) delta = -delta;
        onResize(Math.max(min, Math.min(max, startVal + delta)));
      };
      const up = () => {
        window.removeEventListener("mousemove", move);
        window.removeEventListener("mouseup", up);
        document.body.classList.remove("resizing");
      };
      document.body.classList.add("resizing");
      window.addEventListener("mousemove", move);
      window.addEventListener("mouseup", up);
    },
    [orientation, value, min, max, invert, onResize],
  );

  return (
    <div
      className={`splitter ${orientation}`}
      onMouseDown={onMouseDown}
      role="separator"
      aria-orientation={orientation}
    />
  );
}
