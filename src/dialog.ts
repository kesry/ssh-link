import { useStore } from "./store";

/**
 * Theme-aware variants of window.prompt / window.confirm / window.alert.
 * They render an AppModal driven by the store and resolve with the user answer.
 */

export function themedPrompt(
  title: string,
  message?: string,
  defaultValue = "",
): Promise<string | null> {
  return useStore
    .getState()
    .ask({ kind: "prompt", title, message, defaultValue })
    .then((v) => (typeof v === "string" ? v : null));
}

export function themedConfirm(title: string, message?: string): Promise<boolean> {
  return useStore
    .getState()
    .ask({ kind: "confirm", title, message })
    .then((v) => v === true);
}

export function themedAlert(title: string, message?: string): Promise<void> {
  return useStore
    .getState()
    .ask({ kind: "alert", title, message })
    .then(() => undefined);
}