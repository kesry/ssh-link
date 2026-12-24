import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api";
import { useStore } from "../store";
import { cachedLocalData, ensureLocalData, updateLocalData } from "../localData";
import { themedAlert, themedConfirm } from "../dialog";
import { Icon } from "./Icon";
import { guardCommands } from "../danger";

const LINE_HEIGHT = 20;
interface SendPage {
  id: string;
  name: string;
  content: string;
}

interface PersistedSendState {
  pages: SendPage[];
  activeIndex: number;
  mode: "text" | "hex";
  intervalSec: number;
}

function newPage(name: string, content = ""): SendPage {
  return { id: crypto.randomUUID(), name, content };
}

function hexToBytes(hex: string): Uint8Array {
  const clean = hex.replace(/[^0-9a-fA-F]/g, "");
  const bytes = new Uint8Array(Math.floor(clean.length / 2));
  for (let i = 0; i < bytes.length; i++) {
    bytes[i] = parseInt(clean.slice(i * 2, i * 2 + 2), 16);
  }
  return bytes;
}

/** 0 = 未发送, 1 = 正在发送, 2 = 已发送 */
type DotState = 0 | 1 | 2;

export function SendPanel() {
  const activeId = useStore((s) => s.activeId);
  const initial = cachedLocalData()?.send ?? null;
  const [pages, setPages] = useState<SendPage[]>(
    () => initial?.pages ?? [newPage("第 1 页")],
  );
  const [activeIndex, setActiveIndex] = useState(() => initial?.activeIndex ?? 0);
  const [mode, setMode] = useState<"text" | "hex">(() => initial?.mode ?? "text");
  const [intervalSec, setIntervalSec] = useState(() => initial?.intervalSec ?? 1);
  const sendPagesVersion = useStore((st) => st.sendPagesVersion);
  const localDataVersion = useStore((st) => st.localDataVersion);
  /** Only write back after the stored data has been read (or the lock cleared it). */
  const hydratedRef = useRef(false);
  const [autoMode, setAutoMode] = useState(false);
  const [running, setRunning] = useState(false);
  const [dots, setDots] = useState<DotState[]>([]);

  const cursorRef = useRef(0);
  /** Commands the user already approved in this page (skip re-confirming). */
  const approvedRef = useRef<Set<string>>(new Set());
  const timerRef = useRef<number | null>(null);
  const gutterRef = useRef<HTMLDivElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);

  const safeIndex = Math.min(activeIndex, pages.length - 1);
  const payload = pages[safeIndex]?.content ?? "";

  // Load the encrypted copy on mount and whenever it is (re)loaded or cleared.
  useEffect(() => {
    let disposed = false;
    void ensureLocalData()
      .catch(() => null)
      .then((data) => {
        if (disposed) return;
        const send = data?.send ?? null;
        hydratedRef.current = true;
        if (!send) {
          setPages([newPage("第 1 页")]);
          setActiveIndex(0);
          setMode("text");
          setIntervalSec(1);
          return;
        }
        setPages(send.pages);
        setActiveIndex(Math.min(send.activeIndex, send.pages.length - 1));
        setMode(send.mode);
        setIntervalSec(send.intervalSec);
      });
    return () => {
      disposed = true;
    };
  }, [localDataVersion]);

  // A page may be appended from elsewhere (e.g. multi-line paste); reload it.
  useEffect(() => {
    if (sendPagesVersion === 0) return;
    const data = cachedLocalData()?.send;
    if (!data) return;
    setPages(data.pages);
    setActiveIndex(Math.max(0, data.pages.length - 1));
  }, [sendPagesVersion]);

  // Persist pages / active tab / mode / interval (encrypted, via the backend).
  useEffect(() => {
    if (!hydratedRef.current) return;
    const v: PersistedSendState = { pages, activeIndex: safeIndex, mode, intervalSec };
    updateLocalData({ send: v });
  }, [pages, safeIndex, mode, intervalSec]);

  const lines = useMemo(
    () =>
      mode === "hex"
        ? [payload]
        : payload
            .split("\n")
            .map((l) => l.replace(/\r$/, ""))
            .filter((l) => l.trim() !== ""),
    [payload, mode],
  );
  const total = lines.length;

  /**
   * 视觉行 → 命令行序号。
   * 空行不参与发送（也不算一行），但在编辑框里仍占一行高度；进度指示必须按
   * 视觉行绘制，否则内容里出现空行时圆点会整体上移、与命令行错位
   * （表现为「最后几行没有执行标识」）。
   */
  const rowToCommand = useMemo(() => {
    if (mode === "hex") return [0];
    const map: Array<number | null> = [];
    let command = 0;
    for (const raw of payload.split("\n")) {
      if (raw.replace(/\r$/, "").trim() === "") {
        map.push(null);
      } else {
        map.push(command);
        command++;
      }
    }
    return map;
  }, [payload, mode]);

  const stopAuto = () => {
    if (timerRef.current !== null) {
      window.clearInterval(timerRef.current);
      timerRef.current = null;
    }
    setRunning(false);
  };

  // Editing the command list / switching page / mode restarts progress.
  // Keyed on the effective lines so whitespace-only edits keep the cursor.
  const linesKey = useMemo(() => lines.join("\n"), [lines]);

  useEffect(() => {
    approvedRef.current.clear();
    cursorRef.current = 0;
    setDots(new Array(total).fill(0) as DotState[]);
    if (timerRef.current !== null) {
      window.clearInterval(timerRef.current);
      timerRef.current = null;
    }
    setRunning(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [linesKey, mode, safeIndex]);

  useEffect(() => () => stopAuto(), []);
  useEffect(() => {
    if (!activeId) stopAuto();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeId]);

  const setCurrentContent = (content: string) =>
    setPages((ps) => ps.map((p, i) => (i === safeIndex ? { ...p, content } : p)));

  const addPage = () => {
    const name = `第 ${pages.length + 1} 页`;
    setPages((ps) => [...ps, newPage(name)]);
    setActiveIndex(pages.length);
  };

  const removePage = (idx: number) => {
    if (pages.length <= 1) return;
    setPages((ps) => ps.filter((_, i) => i !== idx));
    setActiveIndex((cur) => (cur >= idx ? Math.max(0, cur - 1) : cur));
  };

  const clearPage = () => setCurrentContent("");

  const bytesFor = (i: number): Uint8Array => {
    if (mode === "hex") {
      const raw = hexToBytes(payload);
      const out = new Uint8Array(raw.length + 1);
      out.set(raw);
      out[raw.length] = 0x0a;
      return out;
    }
    const line = lines[i] ?? "";
    return new TextEncoder().encode(line.endsWith("\r") ? line : `${line}\n`);
  };

  const sendLine = (i: number): void => {
    if (!activeId || i < 0 || i >= total) return;
    setDots((prev) => prev.map((_, j) => (j < i ? 2 : j === i ? 1 : 0)) as DotState[]);
    void api.sessionWrite(activeId, bytesFor(i));
  };

  const markAllDone = () => setDots((prev) => prev.map(() => 2) as DotState[]);

  const sendOne = () => {
    if (!activeId) return;
    let i = cursorRef.current;
    if (i >= total) i = 0;
    sendLine(i);
    cursorRef.current = i + 1;
    if (cursorRef.current >= total) markAllDone();
  };

  const startAuto = () => {
    if (!activeId) return;
    cursorRef.current = 0;
    setRunning(true);
    setDots(new Array(total).fill(0) as DotState[]);
    const tick = () => {
      const i = cursorRef.current;
      if (i >= total) {
        markAllDone();
        if (timerRef.current !== null) {
          window.clearInterval(timerRef.current);
          timerRef.current = null;
        }
        setRunning(false);
        return;
      }
      sendLine(i);
      cursorRef.current = i + 1;
      if (cursorRef.current >= total) markAllDone();
    };
    tick();
    timerRef.current = window.setInterval(tick, Math.max(0.1, intervalSec) * 1000);
  };

  const onSend = () => {
    if (!activeId) return;
    // Empty input must not produce an empty carriage return.
    if (total === 0 || (mode === "hex" ? payload.trim() === "" : lines.every((l) => l.trim() === ""))) {
      void themedAlert("发送", "当前页面没有可发送的内容。");
      return;
    }
    // Screen only the commands we have not already approved in this page.
    const pending = lines.filter((l) => !approvedRef.current.has(l));
    if (pending.length === 0) {
      // Everything was approved already: send without re-asking.
      startSending();
      return;
    }
    void (async () => {
      const outcome = await guardCommands(pending);
      if (!outcome.proceed) return;
      pending.forEach((l) => approvedRef.current.add(l));
      startSending();
    })();
  };

  const startSending = () => {
    if (!activeId) return;
    if (!autoMode) {
      // Manual mode: if the previous round fully completed, ask before re-sending.
      const allDone = total > 0 && dots.length === total && dots.every((d) => d === 2);
      if (allDone) {
        void themedConfirm(
          "重新发送",
          `上一轮命令已全部发送完毕（${total} 行）。\n确定要重新发送吗？`,
        ).then((ok) => {
          if (!ok) return;
          cursorRef.current = 0;
          setDots(new Array(total).fill(0) as DotState[]);
          sendOne();
        });
        return;
      }
      sendOne();
      return;
    }
    if (running) stopAuto();
    else startAuto();
  };

  const syncScroll = () => {
    if (gutterRef.current && textareaRef.current) {
      gutterRef.current.scrollTop = textareaRef.current.scrollTop;
    }
  };

  const sentCount = dots.filter((d) => d === 2).length;

  return (
    <div className="send-panel">
      <div className="send-head">
        <div className="segmented small" role="radiogroup" aria-label="发送方式">
          <button
            role="radio"
            aria-checked={!autoMode}
            className={!autoMode ? "active" : ""}
            onClick={() => {
              stopAuto();
              setAutoMode(false);
            }}
          >
            手动
          </button>
          <button
            role="radio"
            aria-checked={autoMode}
            className={autoMode ? "active" : ""}
            onClick={() => setAutoMode(true)}
          >
            自动
          </button>
        </div>

        <div className="segmented small">
          <button className={mode === "text" ? "active" : ""} onClick={() => setMode("text")}>
            文本
          </button>
          <button className={mode === "hex" ? "active" : ""} onClick={() => setMode("hex")}>
            Hex
          </button>
        </div>

        <label className="send-opt">
          间隔
          <input
            type="number"
            min={0.1}
            step={0.1}
            value={intervalSec}
            onChange={(e) => setIntervalSec(Number(e.target.value) || 1)}
          />
          <span>s</span>
        </label>

        <button className="btn send-btn" disabled={!activeId} onClick={onSend}>
          {autoMode && running ? "停止" : "发送"}
        </button>

        <span className="send-target">
          目标：当前会话
          {total > 0 && ` · ${sentCount}/${total} 行`}
        </span>
      </div>

      <div className="send-tabs">
        {pages.map((p, i) => (
          <div
            key={p.id}
            className={`send-tab ${i === safeIndex ? "active" : ""}`}
            onClick={() => setActiveIndex(i)}
          >
            <span className="send-tab-name">{p.name}</span>
            {pages.length > 1 && (
              <button
                className="send-tab-close"
                title="删除此页"
                onClick={(e) => {
                  e.stopPropagation();
                  removePage(i);
                }}
              >
                <Icon name="close" size={10} />
              </button>
            )}
          </div>
        ))}
        <button className="send-tab-add" title="新增页" onClick={addPage}>
          <Icon name="plus" size={12} />
        </button>
        <button className="send-tab-clear" title="清空当前页" onClick={clearPage}>
          清空
        </button>
      </div>

      <div className="send-editor">
        <div className="send-gutter" ref={gutterRef} style={{ lineHeight: `${LINE_HEIGHT}px` }}>
          {rowToCommand.map((command, row) => (
            <div className="send-gutter-line" key={row} style={{ height: LINE_HEIGHT }}>
              {command !== null && (
                <span
                  className={`send-dot ${
                    dots[command] === 1 ? "active" : dots[command] === 2 ? "done" : ""
                  }`}
                />
              )}
            </div>
          ))}
        </div>
        <textarea
          ref={textareaRef}
          className="send-textarea"
          wrap="off"
          value={payload}
          onChange={(e) => setCurrentContent(e.target.value)}
          onScroll={syncScroll}
          placeholder={"每行一条命令，发送时自动补回车。\n例如：\nls -l /dev | grep net\ndf -h"}
          spellCheck={false}
        />
      </div>
    </div>
  );
}
