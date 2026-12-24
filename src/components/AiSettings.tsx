import { useEffect, useState } from "react";
import { api } from "../api";
import type { McpStatus } from "../types";
import { loadAiConfig, saveAiConfig, type AiConfig } from "../aiGuard";
import { themedAlert } from "../dialog";
import { Icon } from "./Icon";
import { TokenDialog } from "./TokenDialog";

const DURATIONS: { label: string; minutes: number }[] = [
  { label: "15 分钟", minutes: 15 },
  { label: "1 小时", minutes: 60 },
  { label: "8 小时", minutes: 480 },
  { label: "24 小时", minutes: 1440 },
];

const GROUP_KEY = "ssh-link-ai-groups";

function readGroups(): Record<string, boolean> {
  try {
    const v = JSON.parse(localStorage.getItem(GROUP_KEY) || "{}");
    return v && typeof v === "object" ? (v as Record<string, boolean>) : {};
  } catch {
    return {};
  }
}

/** Collapsible settings section so the AI page stays short. */
function Group({
  id,
  title,
  icon,
  defaultOpen,
  children,
}: {
  id: string;
  title: string;
  icon: "plug" | "activity";
  defaultOpen: boolean;
  children: React.ReactNode;
}) {
  const [open, setOpen] = useState<boolean>(() => {
    const map = readGroups();
    return id in map ? Boolean(map[id]) : defaultOpen;
  });

  const toggle = () => {
    setOpen((prev) => {
      const next = !prev;
      const map = readGroups();
      map[id] = next;
      localStorage.setItem(GROUP_KEY, JSON.stringify(map));
      return next;
    });
  };

  return (
    <section className={`ai-group ${open ? "open" : ""}`}>
      <button className="ai-group-head" onClick={toggle}>
        <Icon name={open ? "chevron-down" : "chevron-right"} size={12} />
        <span className="ai-group-title">
          <Icon name={icon} size={13} /> {title}
        </span>
      </button>
      {open && <div className="ai-group-body">{children}</div>}
    </section>
  );
}

function formatRemaining(until: number): string {
  const ms = until - Date.now();
  if (ms <= 0) return "已过期";
  const total = Math.floor(ms / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  return h > 0 ? `${h} 小时 ${m} 分` : m > 0 ? `${m} 分 ${s} 秒` : `${s} 秒`;
}

/** MCP authorization + optional AI model configuration. */
export function AiSettings() {
  const [status, setStatus] = useState<McpStatus | null>(null);
  const [port, setPort] = useState(8642);
  const [busy, setBusy] = useState(false);
  const [tick, setTick] = useState(0);
  /** Selected validity for the next token (minutes). */
  const [minutes, setMinutes] = useState(60);
  /** Plaintext of the token just issued — cleared when the dialog closes. */
  const [issued, setIssued] = useState<string | null>(null);
  const [expiresAt, setExpiresAt] = useState(0);
  const [ai, setAi] = useState<AiConfig>({ enabled: false, endpoint: "", model: "", apiKey: "" });

  // The settings (and the API key) live in the encrypted store, not localStorage.
  useEffect(() => {
    void loadAiConfig()
      .then(setAi)
      .catch(() => undefined);
  }, []);

  const refresh = () => {
    void api.mcpStatus().then((s) => {
      setStatus(s);
      if (s.port) setPort(s.port);
    });
  };

  useEffect(() => {
    refresh();
  }, []);

  // Live countdown for the authorization.
  useEffect(() => {
    const t = window.setInterval(() => setTick((v) => v + 1), 1000);
    return () => window.clearInterval(t);
  }, []);

  /** Issue a new token; the plaintext is shown once in a dialog for copying. */
  const issueToken = async () => {
    setBusy(true);
    try {
      const result = await api.mcpAuthorize(minutes, port);
      setStatus({
        running: result.running,
        port: result.port,
        enabled: result.enabled,
        authorizedUntil: result.authorizedUntil,
        hasToken: result.hasToken,
      });
      setExpiresAt(result.authorizedUntil);
      setIssued(result.token);
    } catch (e) {
      void themedAlert("申请令牌", String(e));
    } finally {
      setBusy(false);
    }
  };

  /** Flip the service switch; the access token is untouched. */
  const toggleService = async (on: boolean) => {
    setBusy(true);
    try {
      setStatus(on ? await api.mcpStart(true) : await api.mcpStart(false));
    } catch (e) {
      void themedAlert("MCP 服务", String(e));
    } finally {
      setBusy(false);
    }
  };

  /** Drop the access token immediately. */
  const revoke = async () => {
    setBusy(true);
    try {
      setStatus(await api.mcpRevoke());
    } catch (e) {
      void themedAlert("MCP 授权", String(e));
    } finally {
      setBusy(false);
    }
  };

  const updateAi = (patch: Partial<AiConfig>) => {
    const next = { ...ai, ...patch };
    setAi(next);
    void saveAiConfig(next).catch((e) =>
      themedAlert("AI 检测设置", `无法保存：${e instanceof Error ? e.message : String(e)}`),
    );
  };

  const endpointUrl = `http://127.0.0.1:${status?.port || port}/mcp`;
  const authorized = Boolean(status && status.authorizedUntil > Date.now());

  return (
    <div className="ai-settings">
      <Group id="mcp" title="MCP 服务器（供 AI 客户端调用）" icon="plug" defaultOpen>
      <p className="settings-hint">
        「服务开关」决定 MCP 服务是否运行。AI 客户端调用时需要在请求头中携带访问令牌
        （Authorization: Bearer），令牌由你在下方申请、有效期自选，到期后需重新申请。
        所有命令都会经过危险命令拦截与敏感信息脱敏。
      </p>

      <div className="field">
        <span>MCP 服务</span>
        <label className="switch-row">
          <input
            type="checkbox"
            disabled={busy}
            checked={Boolean(status?.enabled)}
            onChange={(e) => void toggleService(e.target.checked)}
          />
          <span className="switch-hint">
            {status?.enabled
              ? status.running
                ? "已开启，服务运行中"
                : "已开启，等待启动"
              : "已关闭，AI 客户端无法连接"}
          </span>
        </label>
      </div>

      <div className="field">
        <span>监听端口</span>
        <div className="field-inline">
          <input
            className="text-input narrow"
            type="number"
            min={1024}
            max={65535}
            value={port}
            onChange={(e) => setPort(Number(e.target.value) || 8642)}
          />
          <span className={`mcp-state ${status?.running ? "on" : ""}`}>
            {status?.running ? "运行中" : "未运行"}
          </span>
        </div>
      </div>

      <div className="field">
        <span>服务地址</span>
        <div className="field-inline">
          <code className="mcp-url" data-tick={tick}>
            {endpointUrl}
          </code>
          <button
            className="btn ghost small"
            onClick={() => void navigator.clipboard?.writeText(endpointUrl)}
          >
            复制
          </button>
        </div>
      </div>

      <div className="field">
        <span>申请访问令牌</span>
        <div className="field-inline wrap">
          <div className="segmented small" role="radiogroup" aria-label="令牌有效期">
            {DURATIONS.map((d) => (
              <button
                key={d.minutes}
                role="radio"
                aria-checked={minutes === d.minutes}
                className={minutes === d.minutes ? "active" : ""}
                disabled={busy}
                onClick={() => setMinutes(d.minutes)}
              >
                {d.label}
              </button>
            ))}
          </div>
          <button className="btn primary small" disabled={busy} onClick={() => void issueToken()}>
            申请令牌
          </button>
        </div>
      </div>

      <div className="field">
        <span>当前令牌</span>
        <div className="field-inline">
          <span className={`mcp-badge ${authorized ? "on" : "off"}`}>
            {authorized
              ? `有效，剩余 ${formatRemaining(status!.authorizedUntil)}`
              : "暂无有效令牌，请申请"}
          </span>
          <button className="btn ghost small" disabled={busy || !authorized} onClick={() => void revoke()}>
            立即失效
          </button>
        </div>
      </div>

      </Group>

      <Group id="ai" title="AI 危险命令检测（可选）" icon="activity" defaultOpen={false}>
      <p className="settings-hint">
        不配置时仅用内置规则（始终生效）。配置后命令行先脱敏再交给模型判断，
        取「规则」与「模型」中更严格的结果；模型不可用时自动回退到规则。
      </p>

      <div className="field">
        <span>启用 AI 检测</span>
        <label className="switch-row">
          <input
            type="checkbox"
            checked={ai.enabled}
            onChange={(e) => updateAi({ enabled: e.target.checked })}
          />
          <span className="switch-hint">
            {ai.enabled ? "已启用（需要下方接口与模型）" : "未启用，仅使用本地规则"}
          </span>
        </label>
      </div>

      <div className="field">
        <span>接口地址</span>
        <input
          className="text-input"
          placeholder="https://api.openai.com/v1"
          value={ai.endpoint}
          onChange={(e) => updateAi({ endpoint: e.target.value })}
          spellCheck={false}
        />
      </div>

      <div className="field">
        <span>模型名称</span>
        <input
          className="text-input"
          placeholder="gpt-4o-mini / qwen2.5-7b-instruct …"
          value={ai.model}
          onChange={(e) => updateAi({ model: e.target.value })}
          spellCheck={false}
        />
      </div>

      <div className="field">
        <span>API Key</span>
        <input
          className="text-input"
          type="password"
          placeholder="加密保存在本机，仅用于调用上方接口"
          value={ai.apiKey}
          onChange={(e) => updateAi({ apiKey: e.target.value })}
          spellCheck={false}
        />
      </div>
      </Group>

      {issued !== null && (
        <TokenDialog
          token={issued}
          expiresAt={expiresAt}
          onClose={() => setIssued(null)}
        />
      )}
    </div>
  );
}