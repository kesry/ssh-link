import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import { useStore } from "../store";
import type { FileEntry } from "../types";
import { formatBytes, formatDate } from "../format";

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
  } = useStore();
  const [menu, setMenu] = useState<MenuState | null>(null);
  const fileRef = useRef<HTMLInputElement>(null);

  const entries = dirCache[currentPath] ?? [];

  useEffect(() => {
    const close = () => setMenu(null);
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, []);

  const parent = (() => {
    if (currentPath === "/" || !currentPath) return "/";
    const trimmed = currentPath.replace(/\/+$/, "");
    const idx = trimmed.lastIndexOf("/");
    return idx <= 0 ? "/" : trimmed.slice(0, idx);
  })();

  const joinPath = (name: string) => {
    const base = currentPath.replace(/\/$/, "");
    return `${base}/${name}`;
  };

  const upload = async (files: FileList | null) => {
    if (!activeId || !files) return;
    for (const file of Array.from(files)) {
      const buf = new Uint8Array(await file.arrayBuffer());
      let bin = "";
      for (let i = 0; i < buf.length; i += 0x8000) {
        bin += String.fromCharCode(...buf.subarray(i, i + 0x8000));
      }
      await api.sftpWrite(activeId, joinPath(file.name), btoa(bin));
    }
    await refreshDir();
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
    const name = window.prompt("新建文件名");
    if (!name) return;
    await api.sftpWrite(activeId, joinPath(name), "");
    await refreshDir();
  };

  const createDir = async () => {
    const name = window.prompt("新建目录名");
    if (name) await mkdir(name);
  };

  const showProps = (entry: FileEntry) => {
    window.alert(
      `名称：${entry.name}\n路径：${entry.path}\n类型：${entry.isDir ? "目录" : "文件"}\n` +
        `大小：${entry.isDir ? "—" : formatBytes(entry.size)}\n修改：${formatDate(entry.modified)}\n权限：${entry.permissions}`,
    );
  };

  const menuAction = (fn: () => void) => {
    setMenu(null);
    fn();
  };

  return (
    <div className="dir-panel">
      <div className="panel-head">
        <span className="panel-title ellipsis">📁 {currentPath}</span>
        <span className="panel-actions">
          <button className="icon-btn" title="上级" onClick={() => void navigate(parent)}>
            ↑
          </button>
          <button className="icon-btn" title="刷新" onClick={() => void refreshDir()}>
            ↻
          </button>
          <button className="icon-btn" title="上传" onClick={() => fileRef.current?.click()}>
            ⬆
          </button>
          <button className="icon-btn" title="新建目录" onClick={createDir}>
            ＋
          </button>
          <input
            ref={fileRef}
            type="file"
            multiple
            style={{ display: "none" }}
            onChange={(e) => void upload(e.target.files)}
          />
        </span>
      </div>

      <div
        className="dir-body"
        onContextMenu={(e) => {
          e.preventDefault();
          // No session → no context menu.
          if (!activeId) return;
          setMenu({ x: e.clientX, y: e.clientY, entry: null });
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
              setMenu({ x: ev.clientX, y: ev.clientY, entry: e });
            }}
          >
            <span className="dir-icon">{e.isDir ? "📁" : "📄"}</span>
            <span className="dir-name">{e.name}</span>
            <span className="dir-size">{e.isDir ? "" : formatBytes(e.size)}</span>
            <span className="dir-date">{formatDate(e.modified)}</span>
          </div>
        ))}
        {entries.length === 0 && (
          <div className="dir-empty">{loadingDir ? "加载中…" : activeId ? "空目录" : "等待连接…"}</div>
        )}
      </div>

      <div className="dir-foot">
        {entries.length} 项 · {entries.filter((e) => e.isDir).length} 目录 ·{" "}
        {entries.filter((e) => !e.isDir).length} 文件
      </div>

      {menu && (
        <div
          className="ctx-menu"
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
                    if (window.confirm(`删除「${menu.entry!.name}」？`)) void deleteEntry(menu.entry!);
                  })
                }
              >
                删除<span className="ctx-key">Del</span>
              </div>
              <div
                className="ctx-item"
                onClick={() =>
                  menuAction(() => {
                    const name = window.prompt("重命名为", menu.entry!.name);
                    if (name) void renameEntry(menu.entry!, name);
                  })
                }
              >
                重命名<span className="ctx-key">F2</span>
              </div>
              <div className="ctx-sep" />
              {!menu.entry.isDir && (
                <div className="ctx-item" onClick={() => menuAction(() => void download(menu.entry!))}>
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
                onClick={() => menuAction(() => void navigator.clipboard.writeText(menu.entry!.path))}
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
