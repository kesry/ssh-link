import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";

/**
 * Clipboard helpers with layered fallbacks.
 *
 * Tauri's clipboard plugin is the primary path; when it is unavailable (missing
 * permission, non-Tauri context) we fall back to the async Clipboard API and
 * finally to a hidden textarea + execCommand, which still works in WebKitGTK.
 */

export async function copyText(text: string): Promise<boolean> {
  if (!text) return false;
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