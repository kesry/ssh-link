import { invoke } from "@tauri-apps/api/core";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";

/**
 * Clipboard helpers with layered fallbacks.
 *
 * Order: our own Rust command (talks to GTK directly, no JS permission layer) →
 * the Tauri clipboard plugin JS API → the async Clipboard API → a hidden
 * textarea + execCommand. WebKitGTK is picky, so every layer matters.
 */

const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export async function copyText(text: string): Promise<boolean> {
  if (!text) return false;
  if (inTauri) {
    try {
      await invoke("clipboard_write", { text });
      return true;
    } catch {
      /* try next strategy */
    }
  }
  try {
    await writeText(text);
    return true;
  } catch {
    /* try next strategy */
  }
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    /* try next strategy */
  }
  try {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.setAttribute("readonly", "");
    ta.style.position = "fixed";
    ta.style.top = "-1000px";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(ta);
    return ok;
  } catch {
    return false;
  }
}

export async function readClipboard(): Promise<string> {
  if (inTauri) {
    try {
      const t = await invoke<string>("clipboard_read");
      if (t) return t;
    } catch {
      /* try next strategy */
    }
  }
  try {
    const t = await readText();
    if (t) return t;
  } catch {
    /* try next strategy */
  }
  try {
    if (navigator.clipboard?.readText) {
      const t = await navigator.clipboard.readText();
      if (t) return t;
    }
  } catch {
    /* unavailable */
  }
  return "";
}