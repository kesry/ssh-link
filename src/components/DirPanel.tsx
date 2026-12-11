import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import { useStore } from "../store";
import { themedAlert, themedConfirm, themedPrompt } from "../dialog";
import type { FileEntry } from "../types";
import { formatBytes, formatDate } from "../format";
import { Icon } from "./Icon";
import { useExclusiveMenu } from "../useExclusiveMenu";

interface MenuState {
  x: number;
  y: number;
  entry: FileEntry | null;
}

export function DirPanel() {
  const {
    activeId,
    currentPath,
    dirCache,
    navigate,
    refreshDir,
    loadingDir,
    deleteEntry,
    renameEntry,
    mkdir,
    setTransfer,
    shellCwd,
  } = useStore();
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [menuOpen, setMenuOpen] = useExclusiveMenu("dir-ctx");
  const [moreOpen, setMoreOpen] = useExclusiveMenu("dir-more");
  const [showHidden, setShowHidden] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);
  const dirRef = useRef<HTMLInputElement>(null);

  const all = dirCache[currentPath] ?? [];
  const entries = showHidden ? all : all.filter((e) => !e.name.startsWith("."));

  useEffect(() => {
    const close = () => {
      setMenu(null);
    setMenuOpen(false);
      setMoreOpen(false);
    };
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, []);

  const parent = (() => {
    if (currentPath === "/" || !currentPath) return "/";
    const trimmed = currentPath.replace(/\/+$/, "");
    const idx = trimmed.lastIndexOf("/");
    return idx <= 0 ? "/" : trimmed.slice(0, idx);
  })();

  const joinPath = (name: string) => `${currentPath.replace(/\/$/, "")}/${name}`;

  const ensureDirs = async (base: string, relDir: string) => {
    if (!activeId || !relDir) return;
    let cur = base;
    for (const part of relDir.split("/").filter(Boolean)) {
      cur = `${cur}/${part}`;
      await api.sftpMkdir(activeId, cur).catch(() => undefined);
    }
  };

  const uploadEntries = async (files: File[], base: string, label: string) => {
    if (!activeId || files.length === 0) return;
    const total = files.length;
    setTransfer({ active: true, label, done: 0, total });
    try {
      let done = 0;
      for (const file of files) {
        const rel =
          (file as File & { webkitRelativePath?: string }).webkitRelativePath || file.name;
        const relDir = rel.includes("/") ? rel.slice(0, rel.lastIndexOf("/")) : "";
        if (relDir) await ensureDirs(base, relDir);
        const buf = new Uint8Array(await file.arrayBuffer());
        let bin = "";
        for (let i = 0; i < buf.length; i += 0x8000) {
          bin += String.fromCharCode(...buf.subarray(i, i + 0x8000));
        }
        await api.sftpWrite(activeId, `${base}/${rel}`, btoa(bin));
        done += 1;
        setTransfer({ active: true, label, done, total });
      }
      await refreshDir();
    } finally {
      setTransfer({ active: false, label, done: total, total });
      window.setTimeout(() => setTransfer(null), 2500);
    }
  };

  const download = async (entry: FileEntry) => {
    if (!activeId) return;
    const b64 = await api.sftpRead(activeId, entry.path);
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const url = URL.createObjectURL(new Blob([bytes]));
    const a = document.createElement("a");
    a.href = url;
    a.download = entry.name;
    a.click();
    URL.revokeObjectURL(url);
  };

  const createFile = async () => {
    if (!activeId) return;
    const name = await themedPrompt("新建文件", "文件名", "");
    if (!name) return;
    await api.sftpWrite(activeId, joinPath(name), "");
    await refreshDir();
  };

  const createDir = async () => {
    const name = await themedPrompt("新建目录", "目录名", "");
    if (name) await mkdir(name);
  };

  const showProps = (entry: FileEntry) => {
    void themedAlert(
      "属性",
      `名称：${entry.name}\n路径：${entry.path}\n类型：${entry.isDir ? "目录" : "文件"}\n` +
        `大小：${entry.isDir ? "—" : formatBytes(entry.size)}\n修改：${formatDate(entry.modified)}\n权限：${entry.permissions}`,
    );
  };

  const menuAction = (fn: () => void) => {
    setMenu(null);
    setMenuOpen(false);
    fn();
  };

  return (
    <div className="dir-panel">
      <div className="panel-head">
        <span className="panel-title ellipsis"><Icon name="folder" size={13} /> {currentPath}</span>
        <span className="panel-actions">
          <button
            className="icon-btn"
            title="同步到会话所在目录"
            onClick={() => {
              if (!shellCwd) return;
              void navigate(shellCwd);
              void refreshDir();
            }}
          >
            <Icon name="sync" size={13} />
          </button>
          <button
            className="icon-btn"
            title="上一级"
            onClick={() => void navigate(parent)}
          >
            <Icon name="up" size={13} />
          </button>
          <button className="icon-btn" title="刷新" onClick={() => void refreshDir()}>
            <Icon name="refresh" size={13} />
          </button>
          <span className="more-wrap">
            <button
              className="icon-btn"
              title="更多"
              onClick={(e) => {
                e.stopPropagation();
                setMoreOpen(!moreOpen);
              }}
            >
              <Icon name="more" size={13} />
            </button>
            {moreOpen && (
              <div className="ctx-menu more-menu" data-menu="dir-more" onClick={(e) => e.stopPropagation()}>
                <div
                  className="ctx-item"
                  onClick={() => {
                    setMoreOpen(false);
                    fileRef.current?.click();
                  }}
                >
                  上传文件
                </div>
                <div
                  className="ctx-item"
                  onClick={() => {
                    setMoreOpen(false);
                    dirRef.current?.click();
                  }}
                >
                  上传目录
                </div>
                <div
                  className="ctx-item"
                  onClick={() => {
                    setMoreOpen(false);
                    createDir();
                  }}
                >
                  新建目录
                </div>
                <div
                  className="ctx-item"
                  onClick={() => {
                    setMoreOpen(false);
                    void navigate(parent);
                  }}
                >
                  上级目录
                </div>
                <div className="ctx-sep" />
                <div
                  className="ctx-item"
                  onClick={() => {
                    setShowHidden((v) => !v);
                  }}
                >
                  <span>显示隐藏项目</span>
                  <span className="ctx-check">{showHidden ? "✓" : ""}</span>
                </div>
              </div>
            )}
          </span>
          <input
            ref={fileRef}
            type="file"
            multiple
            style={{ display: "none" }}
            onChange={(e) => {
              const files = e.target.files ? Array.from(e.target.files) : [];
              void uploadEntries(files, currentPath.replace(/\/$/, ""), "上传文件");
              e.target.value = "";
            }}
          />
          <input
            ref={(el) => {
              if (el) el.setAttribute("webkitdirectory", "");
              (dirRef as { current: HTMLInputElement | null }).current = el;
            }}
            type="file"
            multiple
            style={{ display: "none" }}
            onChange={(e) => {
              const files = e.target.files ? Array.from(e.target.files) : [];
              void uploadEntries(files, currentPath.replace(/\/$/, ""), "上传目录");
              e.target.value = "";
            }}
          />
        </span>
      </div>

      <div
        className="dir-body"
        onContextMenu={(e) => {
          e.preventDefault();
          if (!activeId) return;
          setMenu({ x: e.clientX, y: e.clientY, entry: null });
          setMenuOpen(true);
        }}
      >
        {entries.map((e) => (
          <div
            className="dir-row"
            key={e.path}
            onDoubleClick={() => (e.isDir ? void navigate(e.path) : void download(e))}
            onContextMenu={(ev) => {
              ev.preventDefault();
              ev.stopPropagation();
              if (!activeId) return;
              setMenu({ x: ev.clientX, y: ev.clientY, entry: e });
              setMenuOpen(true);
            }}
          >
            <span className="dir-icon"><Icon name={e.isDir ? "folder" : "file"} size={12} /></span>
            <span className="dir-name">{e.name}</span>
            <span className="dir-size">{e.isDir ? "" : formatBytes(e.size)}</span>
            <span className="dir-date">{formatDate(e.modified)}</span>
          </div>
        ))}
        {entries.length === 0 && (
          <div className="dir-empty">
            {loadingDir ? "加载中…" : activeId ? "空目录" : "等待连接…"}
          </div>
        )}
      </div>

      <div className="dir-foot">
        {entries.length} 项 · {entries.filter((e) => e.isDir).length} 目录 ·{" "}
        {entries.filter((e) => !e.isDir).length} 文件
        {!showHidden && all.length !== entries.length && (
          <span className="dir-hidden-hint"> · 已隐藏 {all.length - entries.length} 项</span>
        )}
      </div>

      {menu && menuOpen && (
        <div
          className="ctx-menu"
          data-menu="dir-ctx"
          style={{ left: menu.x, top: menu.y }}
          onMouseDown={(e) => e.stopPropagation()}
          onClick={(e) => e.stopPropagation()}
        >
          {menu.entry ? (
            <>
              <div className="ctx-item" onClick={() => menuAction(() => void refreshDir())}>
                刷新<span className="ctx-key">F5</span>
              </div>
              <div
                className="ctx-item"
                onClick={() =>
                  menuAction(() => {
                    void themedConfirm("删除", `确定删除「${menu.entry!.name}」？`).then(
                      (ok) => {
                        if (ok) void deleteEntry(menu.entry!);
                      },
                    );
                  })
                }
              >
                删除<span className="ctx-key">Del</span>
              </div>
              <div
                className="ctx-item"
                onClick={() =>
                  menuAction(() => {
                    void themedPrompt("重命名", "新名称", menu.entry!.name).then((name) => {
                      if (name) void renameEntry(menu.entry!, name);
                    });
                  })
                }
              >
                重命名<span className="ctx-key">F2</span>
              </div>
              <div className="ctx-sep" />
              {!menu.entry.isDir && (
                <div
                  className="ctx-item"
                  onClick={() => menuAction(() => void download(menu.entry!))}
                >
                  下载<span className="ctx-key">F3</span>
                </div>
              )}
              <div className="ctx-item" onClick={() => menuAction(() => fileRef.current?.click())}>
                上传到当前文件夹<span className="ctx-key">F4</span>
              </div>
              <div className="ctx-sep" />
              <div className="ctx-item" onClick={() => menuAction(createDir)}>
                新建目录<span className="ctx-key">Ctrl+Shift+N</span>
              </div>
              <div className="ctx-item" onClick={() => menuAction(() => void createFile())}>
                新建文件<span className="ctx-key">Ctrl+N</span>
              </div>
              <div className="ctx-sep" />
              <div
                className="ctx-item"
                onClick={() =>
                  menuAction(() => void navigator.clipboard.writeText(menu.entry!.path))
                }
              >
                复制路径
              </div>
              <div className="ctx-item" onClick={() => menuAction(() => showProps(menu.entry!))}>
                属性<span className="ctx-key">Alt+Return</span>
              </div>
            </>
          ) : (
            <>
              <div className="ctx-item" onClick={() => menuAction(() => void refreshDir())}>
                刷新<span className="ctx-key">F5</span>
              </div>
              <div className="ctx-sep" />
              <div className="ctx-item" onClick={() => menuAction(createDir)}>
                新建目录<span className="ctx-key">Ctrl+Shift+N</span>
              </div>
              <div className="ctx-item" onClick={() => menuAction(() => void createFile())}>
                新建文件<span className="ctx-key">Ctrl+N</span>
              </div>
              <div className="ctx-item" onClick={() => menuAction(() => fileRef.current?.click())}>
                上传到当前文件夹<span className="ctx-key">F4</span>
              </div>
              <div className="ctx-item" onClick={() => menuAction(() => dirRef.current?.click())}>
                上传目录<span className="ctx-key">F5</span>
              </div>
              <div className="ctx-sep" />
              <div
                className="ctx-item"
                onClick={() => menuAction(() => void navigator.clipboard.writeText(currentPath))}
              >
                复制目录路径
              </div>
            </>
          )}
        </div>
      )}
    </div>
  );
}
