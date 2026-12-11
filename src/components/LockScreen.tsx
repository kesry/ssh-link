import { useEffect, useRef, useState } from "react";
import { useStore } from "../store";

/**
 * Full-screen gate shown before hosts can be loaded:
 * - `unlock`: a master password exists and must be entered.
 * - `setup`: first run (or upgrade without a password) — must set one.
 */
export function LockScreen() {
  const lock = useStore((s) => s.lock);
  const unlock = useStore((s) => s.unlock);
  const setMasterPassword = useStore((s) => s.setMasterPassword);

  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    setPassword("");
    setConfirm("");
    setError("");
    requestAnimationFrame(() => inputRef.current?.focus());
  }, [lock?.kind]);

  if (!lock) return null;
  const isSetup = lock.kind === "setup";

  const submit = async () => {
    setError("");
    if (isSetup) {
      if (password.trim().length < 4) {
        setError("密码至少需要 4 个字符");
        return;
      }
      if (password !== confirm) {
        setError("两次输入的密码不一致");
        return;
      }
      setBusy(true);
      try {
        await setMasterPassword(password);
      } catch (e) {
        setError(String(e));
      } finally {
        setBusy(false);
      }
      return;
    }
    if (!password) {
      setError("请输入密码");
      return;
    }
    setBusy(true);
    try {
      const ok = await unlock(password);
      if (!ok) {
        setError("密码错误，请重试");
        setPassword("");
        requestAnimationFrame(() => inputRef.current?.focus());
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="lock-screen">
      <div className="lock-card">
        <div className="lock-logo">
          <svg width="20" height="20" viewBox="0 0 24 24" fill="currentColor" aria-hidden>
            <path d="M13 2 4.5 13.5h6L11 22l8.5-11.5h-6L13 2z" />
          </svg>
          <span>SSH LINK</span>
        </div>
        <h1 className="lock-title">{isSetup ? "设置主密码" : "输入主密码"}</h1>
        <p className="lock-hint">
          {isSetup
            ? "主机信息（地址、用户名、密码）将用该密码派生的密钥加密保存。密码不会被保存，请务必牢记；忘记密码将无法恢复已保存的主机。"
            : "已检测到受密码保护的主机数据文件，请输入主密码解锁后继续。"}
        </p>

        <label className="field">
          <span>主密码</span>
          <input
            ref={inputRef}
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && void submit()}
            placeholder={isSetup ? "至少 4 个字符" : "请输入主密码"}
            autoComplete="off"
          />
        </label>

        {isSetup && (
          <label className="field">
            <span>确认密码</span>
            <input
              type="password"
              value={confirm}
              onChange={(e) => setConfirm(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && void submit()}
              placeholder="再次输入"
              autoComplete="off"
            />
          </label>
        )}

        {error && <div className="lock-error">{error}</div>}

        <button className="btn primary lock-submit" disabled={busy} onClick={() => void submit()}>
          {busy ? "处理中…" : isSetup ? "设置并继续" : "解锁"}
        </button>
      </div>
    </div>
  );
}