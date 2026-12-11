import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import { useStore, type Snippet } from "../store";
import { Icon } from "./Icon";
import { useExclusiveMenu } from "../useExclusiveMenu";

/** Command bar with command history and saved quick commands. */
export function CommandBar() {
  const activeId = useStore((s) => s.activeId);
  const history = useStore((s) => s.history);
  const snippets = useStore((s) => s.snippets);
  const addHistory = useStore((s) => s.addHistory);
  const clearHistory = useStore((s) => s.clearHistory);
  const saveSnippet = useStore((s) => s.saveSnippet);
  const removeSnippet = useStore((s) => s.removeSnippet);
  const ask = useStore((s) => s.ask);

  const [cmd, setCmd] = useState("");
  const [panel, setPanel] = useState<"history" | "snippet" | null>(null);
  const [popOpen, setPopOpen] = useExclusiveMenu("cmdbar-pop");
  const [histIdx, setHistIdx] = useState(-1);
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const close = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) setPanel(null);
    };
    window.addEventListener("mousedown", close);
    return () => window.removeEventListener("mousedown", close);
  }, []);

  const run = (text: string) => {
    if (!activeId || !text.trim()) return;
    void api.sessionWrite(activeId, new TextEncoder().encode(text + "\n"));
    addHistory(text);
    setCmd("");
    setHistIdx(-1);
    setPanel(null);
  };

  const send = () => run(cmd);

  // ArrowUp / ArrowDown walk through history, like a normal shell.
  const onKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter") {
      send();
      return;
    }
    if (e.key === "ArrowUp") {
      e.preventDefault();
      if (history.length === 0) return;
      const next = Math.min(histIdx + 1, history.length - 1);
      setHistIdx(next);
      setCmd(history[next]);
      return;
    }
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (histIdx <= 0) {
        setHistIdx(-1);
        setCmd("");
        return;
      }
      const next = histIdx - 1;
      setHistIdx(next);
      setCmd(history[next]);
    }
  };

  const addSnippet = async () => {
    const command = cmd.trim();
    if (!command) {
      void ask({ kind: "alert", title: "快捷命令", message: "请先在输入框里填写要保存的命令。" });
      return;
    }
    const name = await ask({
      kind: "prompt",
      title: "保存为快捷命令",
      message: "给这条命令起个名字，方便以后一键执行。",
      defaultValue: command.length > 24 ? command.slice(0, 24) : command,
    });
    if (typeof name !== "string" || !name.trim()) return;
    const snippet: Snippet = { id: crypto.randomUUID(), name: name.trim(), command };
    saveSnippet(snippet);
    setPanel("snippet");
  };

  return (
    <div className="commandbar" ref={wrapRef}>
      <span className="cmd-prompt">$</span>
      <input
        value={cmd}
        onChange={(e) => {
          setCmd(e.target.value);
          setHistIdx(-1);
        }}
        onKeyDown={onKeyDown}
        placeholder="输入命令, Enter 执行（↑↓ 浏览历史）"
        disabled={!activeId}
      />

      <div className="cmd-tools">
        <button
          className={`cmd-tool ${panel === "history" ? "active" : ""}`}
          disabled={!activeId}
          title="命令历史"
          onClick={() => {
            const next = panel === "history" ? null : "history";
            setPanel(next);
            setPopOpen(next !== null);
          }}
        >
          <Icon name="history" size={13} />
          <span>历史</span>
        </button>
        <button
          className={`cmd-tool ${panel === "snippet" ? "active" : ""}`}
          disabled={!activeId}
          title="快捷命令"
          onClick={() => {
            const next = panel === "snippet" ? null : "snippet";
            setPanel(next);
            setPopOpen(next !== null);
          }}
        >
          <Icon name="snippet" size={13} />
          <span>快捷</span>
        </button>
      </div>

      {panel === "history" && popOpen && (
        <div className="cmd-pop history-pop" data-menu="cmdbar-pop">
          <div className="cmd-pop-head">
            <span>命令历史</span>
            <button
              className="cmd-pop-link"
              disabled={history.length === 0}
              onClick={() => clearHistory()}
            >
              清空
            </button>
          </div>
          <div className="cmd-pop-body">
            {history.length === 0 && <div className="cmd-pop-empty">暂无历史命令</div>}
            {history.map((h, i) => (
              <button className="cmd-pop-item mono" key={`${h}-${i}`} onClick={() => run(h)}>
                <span className="cmd-pop-text ellipsis">{h}</span>
                <span className="cmd-pop-act">执行</span>
              </button>
            ))}
          </div>
        </div>
      )}

      {panel === "snippet" && popOpen && (
        <div className="cmd-pop snippet-pop" data-menu="cmdbar-pop">
          <div className="cmd-pop-head">
            <span>快捷命令</span>
            <button className="cmd-pop-link" onClick={() => void addSnippet()}>
              保存当前输入
            </button>
          </div>
          <div className="cmd-pop-body">
            {snippets.length === 0 && (
              <div className="cmd-pop-empty">
                还没有快捷命令。输入命令后点「保存当前输入」即可添加。
              </div>
            )}
            {snippets.map((s) => (
              <div className="cmd-pop-item" key={s.id}>
                <button className="cmd-pop-main" onClick={() => run(s.command)} title={s.command}>
                  <span className="cmd-pop-name ellipsis">{s.name}</span>
                  <span className="cmd-pop-cmd mono ellipsis">{s.command}</span>
                </button>
                <button
                  className="cmd-pop-act danger"
                  title="删除"
                  onClick={() => removeSnippet(s.id)}
                >
                  删除
                </button>
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}