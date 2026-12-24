/**
 * Command safety gate: always-on rules + optional AI model.
 *
 * When no AI endpoint is configured the app runs purely on local rules.
 * When configured, the (redacted) command is sent to the model and the stricter
 * of the two verdicts wins. Any network/parse failure silently falls back to
 * the rule verdict so the UI never blocks on a flaky model.
 */
import { api } from "./api";
import { ruleAnalyze, type RiskLevel, type RiskResult } from "./rules";
import { redact } from "./redact";
import type { AiConfig } from "./types";

export type { AiConfig };

/** Where releases before 0.3.11 kept the settings, API key included, in
 *  plaintext. It is moved to the encrypted store on first use. */
const LEGACY_KEY = "ssh-link-ai";

const NO_AI: AiConfig = { enabled: false, endpoint: "", model: "", apiKey: "" };

const RANK: Record<RiskLevel, number> = { safe: 0, confirm: 1, block: 2 };

/**
 * Load the AI settings. While the hosts are locked (or when the backend is
 * unavailable) the key cannot be read, so the model counts as not configured.
 */
export async function loadAiConfig(): Promise<AiConfig> {
  let cfg: AiConfig;
  try {
    cfg = await api.getAiConfig();
  } catch {
    return { ...NO_AI };
  }
  // One-time move of a configuration saved by an older release.
  if (!cfg.endpoint) {
    try {
      const raw = localStorage.getItem(LEGACY_KEY);
      if (raw) {
        const v = JSON.parse(raw) as Partial<AiConfig>;
        const legacy: AiConfig = {
          enabled: Boolean(v.enabled),
          endpoint: String(v.endpoint ?? ""),
          model: String(v.model ?? ""),
          apiKey: String(v.apiKey ?? ""),
        };
        if (legacy.endpoint) {
          await api.saveAiConfig(legacy);
          localStorage.removeItem(LEGACY_KEY);
          return legacy;
        }
      }
    } catch {
      /* keep the stored settings */
    }
  }
  return cfg;
}

export async function saveAiConfig(cfg: AiConfig): Promise<void> {
  await api.saveAiConfig(cfg);
  localStorage.removeItem(LEGACY_KEY);
}

/** Whether an AI model is configured well enough to be consulted. */
export function aiConfigured(cfg: AiConfig): boolean {
  return Boolean(cfg.enabled && cfg.endpoint.trim() && cfg.model.trim());
}

const SYSTEM_PROMPT = [
  "你是一个 Linux 服务器命令安全审查器。",
  "判断用户给出的 shell 命令在远程生产服务器上执行的风险等级。",
  '只输出 JSON：{"level":"safe|confirm|block","reason":"简短中文原因"}。',
  "block：会摧毁系统或数据且几乎不可能是正常操作（如 rm -rf /、mkfs、dd 覆写磁盘、fork 炸弹）。",
  "confirm：可能造成不可逆破坏或影响服务（如 rm -rf 某个目录、关机重启、改分区、覆盖系统配置）。",
  "safe：其余常规命令。",
].join("\n");

async function aiAnalyze(cmd: string, cfg: AiConfig): Promise<RiskResult | null> {
  const controller = new AbortController();
  const timer = window.setTimeout(() => controller.abort(), 6000);
  try {
    const body = {
      model: cfg.model,
      temperature: 0,
      messages: [
        { role: "system", content: SYSTEM_PROMPT },
        // Never leak credentials: the command is redacted before leaving.
        { role: "user", content: redact(cmd) },
      ],
    };
    const res = await fetch(cfg.endpoint.replace(/\/$/, "") + "/chat/completions", {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        ...(cfg.apiKey ? { Authorization: `Bearer ${cfg.apiKey}` } : {}),
      },
      body: JSON.stringify(body),
      signal: controller.signal,
    });
    if (!res.ok) return null;
    const data = await res.json();
    const text: string = data?.choices?.[0]?.message?.content ?? "";
    const match = text.match(/\{[\s\S]*\}/);
    if (!match) return null;
    const parsed = JSON.parse(match[0]) as { level?: string; reason?: string };
    const level = parsed.level;
    if (level !== "safe" && level !== "confirm" && level !== "block") return null;
    return {
      level,
      reason: parsed.reason?.trim() || "AI 判定该命令存在风险",
      source: "ai",
    };
  } catch {
    return null;
  } finally {
    window.clearTimeout(timer);
  }
}

/** Rules only — instant, used for keystroke-level checks. */
export function analyzeCommandSync(cmd: string): RiskResult {
  return ruleAnalyze(cmd);
}

/** Rules + optional AI. Never throws. */
export async function analyzeCommand(cmd: string): Promise<RiskResult> {
  const rule = ruleAnalyze(cmd);
  // A hard block is final — no model gets to downgrade it.
  if (rule.level === "block") return rule;

  const cfg = await loadAiConfig();
  if (!aiConfigured(cfg)) return rule;

  const ai = await aiAnalyze(cmd, cfg);
  if (!ai) return rule;
  // Keep whichever verdict is stricter.
  return RANK[ai.level] > RANK[rule.level] ? ai : rule;
}
