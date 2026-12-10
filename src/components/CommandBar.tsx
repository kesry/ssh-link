import { useState } from "react";
import { api } from "../api";
import { useStore } from "../store";

export function CommandBar() {
  const activeId = useStore((s) => s.activeId);
  const [cmd, setCmd] = useState("");

  const send = () => {
    if (!activeId || !cmd.trim()) return;
    const bytes = new TextEncoder().encode(cmd + "\n");
    void api.sessionWrite(activeId, bytes);
    setCmd("");
  };

  return (
    <div className="commandbar">
      <span className="cmd-prompt">$</span>
      <input
        value={cmd}
        onChange={(e) => setCmd(e.target.value)}
        onKeyDown={(e) => e.key === "Enter" && send()}
        placeholder="输入命令, Enter 执行"
        disabled={!activeId}
      />
      <button className="btn ghost" disabled={!activeId} title="历史">历史</button>
      <button className="btn ghost" disabled={!activeId} title="快捷">快捷</button>
    </div>
  );
}
