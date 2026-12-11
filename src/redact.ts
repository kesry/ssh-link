/**
 * Client-side secret redaction.
 *
 * Anything we hand to a remote AI model passes through here first: passwords,
 * tokens, keys and private keys are masked so credentials never leave the
 * machine. Mirrors `ssh_link_core::guard::redact` on the Rust side.
 */

const SECRET_KEYS = [
  "password",
  "passwd",
  "pwd",
  "secret",
  "token",
  "api_key",
  "apikey",
  "access_key",
  "secret_key",
  "private_key",
  "passphrase",
  "credential",
  "authorization",
  "cookie",
];

const SECRET_VALUE_PATTERNS: RegExp[] = [
  /ghp_[A-Za-z0-9]{20,}/g,
  /sk-[A-Za-z0-9]{16,}/g,
  /AKIA[0-9A-Z]{16}/g,
  /-----BEGIN [^-]*PRIVATE KEY-----[\s\S]*?-----END [^-]*PRIVATE KEY-----/g,
  /ssh-rsa AAAA[A-Za-z0-9+/=]+/g,
  /ssh-ed25519 AAAA[A-Za-z0-9+/=]+/g,
  /Bearer\s+[A-Za-z0-9._-]{10,}/gi,
];

export function redact(text: string): string {
  let out = text;

  // 1) Whole private-key blocks first (they span many lines).
  out = out.replace(
    /-----BEGIN [^-]*PRIVATE KEY-----[\s\S]*?-----END [^-]*PRIVATE KEY-----/g,
    "[已脱敏: 私钥内容]",
  );

  // 2) key=value / key: value style secrets, line by line.
  out = out
    .split("\n")
    .map((line) => {
      const lower = line.toLowerCase();
      for (const key of SECRET_KEYS) {
        const idx = lower.indexOf(key);
        if (idx < 0) continue;
        const after = line.slice(idx + key.length);
        const m = after.match(/^\s*[=:]\s*(.+)$/);
        if (m && m[1].trim()) {
          return `${line.slice(0, idx + key.length)}***[已脱敏]`;
        }
      }
      return line;
    })
    .join("\n");

  // 3) Well-known token shapes anywhere.
  for (const re of SECRET_VALUE_PATTERNS) {
    out = out.replace(re, "[已脱敏: 密钥/令牌]");
  }
  return out;
}
