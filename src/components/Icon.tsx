/**
 * Unified SVG icon set. Every icon inherits `currentColor`, so it always
 * matches the active theme / accent color.
 */
import type { CSSProperties } from "react";

export type IconName =
  | "bolt"
  | "search"
  | "record"
  | "stop"
  | "copy"
  | "clear"
  | "play"
  | "bell"
  | "settings"
  | "sun"
  | "moon"
  | "minimize"
  | "maximize"
  | "close"
  | "plus"
  | "up"
  | "refresh"
  | "sync"
  | "more"
  | "folder"
  | "file"
  | "server"
  | "plug"
  | "disk"
  | "chip"
  | "memory"
  | "network"
  | "activity"
  | "history"
  | "snippet"
  | "info"
  | "upload"
  | "lock"
  | "chevron-down"
  | "chevron-right"
  | "tunnel"
  | "link";

const PATHS: Record<IconName, string> = {
  bolt: "M13 2 4.5 13.5h6L11 22l8.5-11.5h-6L13 2z",
  search:
    "M10.5 3a7.5 7.5 0 1 0 4.55 13.46l4.25 4.24 1.4-1.4-4.24-4.25A7.5 7.5 0 0 0 10.5 3zm0 2a5.5 5.5 0 1 1 0 11 5.5 5.5 0 0 1 0-11z",
  record: "M12 5a7 7 0 1 0 0 14 7 7 0 0 0 0-14z",
  stop: "M6 6h12v12H6z",
  copy: "M8 3h9a2 2 0 0 1 2 2v9h-2V5H8V3zM5 7h9a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2zm0 2v10h9V9H5z",
  clear: "M4 5h16v2H4V5zm2 4h12l-1 11H7L6 9zm4-6h4v2h-4V3z",
  play: "M8 5l11 7-11 7V5z",
  bell:
    "M12 3a5 5 0 0 1 5 5v3.6l1.7 2.9A1 1 0 0 1 17.8 16H6.2a1 1 0 0 1-.9-1.5L7 11.6V8a5 5 0 0 1 5-5zm0 15a2.5 2.5 0 0 1-2.45-2h4.9A2.5 2.5 0 0 1 12 18z",
  settings:
    "M12 8.5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7zM3 12c0-.5 0-.9.1-1.3l-1.6-1.2 1.9-3.3 1.9.7c.7-.5 1.4-.9 2.2-1.2L8 3.6h4l.5 2.1c.8.3 1.5.7 2.2 1.2l1.9-.7 1.9 3.3-1.6 1.2c.1.4.1.8.1 1.3s0 .9-.1 1.3l1.6 1.2-1.9 3.3-1.9-.7c-.7.5-1.4.9-2.2 1.2L12 20.4H8l-.5-2.1c-.8-.3-1.5-.7-2.2-1.2l-1.9.7-1.9-3.3 1.6-1.2c-.1-.4-.1-.8-.1-1.3z",
  sun:
    "M12 6.5a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11zM11 1h2v3h-2V1zm0 19h2v3h-2v-3zM1 11h3v2H1v-2zm19 0h3v2h-3v-2zM4.2 5.6l1.4-1.4 2.1 2.1-1.4 1.4-2.1-2.1zm12.1 12.1 1.4-1.4 2.1 2.1-1.4 1.4-2.1-2.1zM18.4 4.2l1.4 1.4-2.1 2.1-1.4-1.4 2.1-2.1zM6.3 16.3l1.4 1.4-2.1 2.1-1.4-1.4 2.1-2.1z",
  moon: "M13 2a9.5 9.5 0 1 0 8.5 13.8A8 8 0 0 1 13 2z",
  minimize: "M4 11h16v2H4z",
  maximize: "M5 5h14v14H5V5zm2 2v10h10V7H7z",
  close: "M6.2 5l5.8 5.8L17.8 5 19 6.2 13.2 12l5.8 5.8-1.2 1.2-5.8-5.8L6.2 19 5 17.8 10.8 12 5 6.2z",
  plus: "M11 4h2v7h7v2h-7v7h-2v-7H4v-2h7V4z",
  up: "M12 5l7 7-1.4 1.4L13 8.8V20h-2V8.8L6.4 13.4 5 12l7-7z",
  refresh:
    "M12 4a8 8 0 0 1 7.6 5.5h-2.2A6 6 0 0 0 6.3 9H9v2H3V5h2v2.3A8 8 0 0 1 12 4zm7 8h2v6h-2v-2.3A8 8 0 0 1 4.4 14.5h2.2A6 6 0 0 0 17.7 15H15v-2h4z",
  sync:
    "M7 7h9V4l5 4.5L16 13v-3H7a3 3 0 0 0 0 6h2v2H7A5 5 0 0 1 7 7zm10 10H8v3l-5-4.5L8 11v3h9a3 3 0 0 0 0-6h-2V6h2a5 5 0 0 1 0 10z",
  more: "M6 10.5a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3zm6 0a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3zm6 0a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3z",
  folder:
    "M3 6a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6z",
  file: "M6 2h8l4 4v16H6V2zm7 1.5V7h3.5L13 3.5z",
  server:
    "M4 4h16v6H4V4zm0 10h16v6H4v-6zm3-8h2v2H7V6zm0 10h2v2H7v-2z",
  plug: "M9 2v5H7V2h2zm6 0v5h-2V2h2zM6 8h12v3a6 6 0 0 1-5 5.9V22h-2v-5.1A6 6 0 0 1 6 11V8z",
  disk: "M4 4h16v5H4V4zm0 6h16v5H4v-5zm0 6h16v4H4v-4zm3-4h2v1H7v-1zm0 6h2v1H7v-1zm0-12h2v1H7V6z",
  chip:
    "M9 2h2v2h2V2h2v2h3v3h2v2h-2v2h2v2h-2v3h-3v2h-2v-2h-2v2H9v-2H6v-3H4v-2h2v-2H4V9h2V6h3V2zm0 7v6h6V9H9z",
  memory:
    "M3 6h18v9H3V6zm2 11h2v2H5v-2zm4 0h2v2H9v-2zm4 0h2v2h-2v-2zm4 0h2v2h-2v-2zM6 8v5h12V8H6z",
  network:
    "M12 2a3 3 0 0 1 3 3c0 1.3-.8 2.4-2 2.8V10h4a2 2 0 0 1 2 2v1.2a3 3 0 1 1-2 0V12h-4v4h1.2a3 3 0 1 1 0 2H10.8a3 3 0 1 1 0-2H12v-4H8v1.2a3 3 0 1 1-2 0V12a2 2 0 0 1 2-2h4V7.8A3 3 0 0 1 12 2z",
  activity: "M3 12h3.5l2.5-6 3 12 2.5-6H21v2h-4.2l-3.3 7.8-3-12L8.6 14H3v-2z",
  history:
    "M12 4a8 8 0 1 1-7.5 5.3H2.3A10 10 0 1 0 12 2v2zm1 3v5.6l4.2 2.5-1 1.7L11 13.7V7h2zM2 4h4v4H4V6H2V4z",
  snippet:
    "M5 3h14v4h-2V5H7v2H5V3zm-2 5h18v13H3V8zm4 3v2h10v-2H7zm0 4v2h7v-2H7z",
  info: "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20zm1 15h-2v-6h2v6zm0-8h-2V7h2v2z",
  upload: "M12 3l6 6h-4v7h-4V9H6l6-6zM4 18h16v3H4v-3z",
  lock:
    "M12 2a4 4 0 0 1 4 4v2h1a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V10a2 2 0 0 1 2-2h1V6a4 4 0 0 1 4-4zm0 2a2 2 0 0 0-2 2v2h4V6a2 2 0 0 0-2-2zm0 9a2 2 0 0 0-1 3.7V19h2v-2.3A2 2 0 0 0 12 13z",
  "chevron-down": "M12 15.5 5 8.5 6.4 7.1 12 12.7 17.6 7.1 19 8.5z",
  "chevron-right": "M8.5 5 15.5 12 8.5 19 7.1 17.6 12.7 12 7.1 6.4z",
  tunnel:
    "M4 9h5v2H4a2 2 0 0 0 0 4h5v2H4a4 4 0 0 1 0-8zm11 0h5a4 4 0 0 1 0 8h-5v-2h5a2 2 0 0 0 0-4h-5V9zm-6 2h6v2H9v-2z",
  link:
    "M10.6 13.4a1 1 0 0 1 0-1.4l1.4-1.4a1 1 0 1 1 1.4 1.4l-1.4 1.4a1 1 0 0 1-1.4 0zm-3.3 4.9a4 4 0 0 1-2.8-6.9l2.8-2.8a4 4 0 0 1 5.7 0l-1.4 1.4a2 2 0 0 0-2.9 0L6.7 12.8a2 2 0 0 0 2.9 2.9l1.4-1.5 1.4 1.4-1.4 1.4a4 4 0 0 1-2.7 1.3zm9.4-9.4-2.8 2.8a4 4 0 0 1-5.7 0l1.4-1.4a2 2 0 0 0 2.9 0l2.8-2.8a2 2 0 0 0-2.9-2.9l-1.4 1.5-1.4-1.4 1.4-1.4a4 4 0 0 1 5.7 5.7z",
};

export function Icon({
  name,
  size = 14,
  style,
  className,
  title,
}: {
  name: IconName;
  size?: number;
  style?: CSSProperties;
  className?: string;
  title?: string;
}) {
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="currentColor"
      style={{ display: "block", flex: "none", ...style }}
      aria-hidden={title ? undefined : true}
      role={title ? "img" : undefined}
    >
      {title ? <title>{title}</title> : null}
      <path d={PATHS[name]} />
    </svg>
  );
}