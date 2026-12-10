import { useRef, useState } from "react";
import { api } from "../api";
import { useStore } from "../store";
import { formatBytes, formatDate } from "../format";

export function DirectoryTable() {
  const {
    activeId,
    currentPath,
    dirCache,
    navigate,
    refreshDir,
    loadingDir,
  } = useStore();
  const [filter, setFilter] = useState("");
  const fileRef = useRef<HTMLInputElement>(null);

  const entries = (dirCache[currentPath] ?? []).filter((e) =>
    e.name.toLowerCase().includes(filter.toLowerCase()),
  );

  const parent = (() => {
    if (currentPath === "/" || !currentPath) return "/";
    const trimmed = currentPath.replace(/\/+$/, "");
    const idx = trimmed.lastIndexOf("/");
    return idx <= 0 ? "/" : trimmed.slice(0, idx);
  })();

  const onUpload = async (files: FileList | null) => {
    if (!activeId || !files) return;
    for (const file of Array.from(files)) {
      const buf = new Uint8Array(await file.arrayBuffer());
      let bin = "";
      for (let i = 0; i < buf.length; i += 0x8000) {
        bin += String.fromCharCode(...buf.subarray(i, i + 0x8000));
      }
      await api.sftpWrite(activeId, `${currentPath.replace(/\/$/, "")}/${file.name}`, btoa(bin));
    }
    await refreshDir();
  };

  const onDownload = async (path: string, name: string) => {
    if (!activeId) return;
    const b64 = await api.sftpRead(activeId, path);
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const url = URL.createObjectURL(new Blob([bytes]));
    const a = document.createElement("a");
    a.href = url;
    a.download = name;
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <div className="dirtable">
      <div className="panel-head">
        <span className="panel-title">
          ▦ 当前目录 <span className="path-chip">{currentPath}</span>
        </span>
        <span className="dir-tools">
          <input
            className="dir-filter"
            placeholder="筛选名称.."
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
          <button className="icon-btn" title="上传" onClick={() => fileRef.current?.click()}>⬆ 上传</button>
          <button className="icon-btn" title="刷新" onClick={() => void refreshDir()}>↻ 刷新</button>
          <button className="icon-btn" title="上级" onClick={() => void navigate(parent)}>⬆ 上级</button>
          <input
            ref={fileRef}
            type="file"
            multiple
            style={{ display: "none" }}
            onChange={(e) => void onUpload(e.target.files)}
          />
        </span>
      </div>
      <div className="dir-body">
        <div className="dir-row dir-header">
          <span className="col-name">名称</span>
          <span className="col-size">大小</span>
          <span className="col-date">修改日期</span>
          <span className="col-perm">权限</span>
        </div>
        {entries.map((e) => (
          <div
            className="dir-row"
            key={e.path}
            onDoubleClick={() => (e.isDir ? void navigate(e.path) : void onDownload(e.path, e.name))}
          >
            <span className="col-name">
              <span className="dir-icon">{e.isDir ? "📁" : "📄"}</span>
              <span className="dir-name">{e.name}</span>
            </span>
            <span className="col-size">{e.isDir ? "—" : formatBytes(e.size)}</span>
            <span className="col-date">{formatDate(e.modified)}</span>
            <span className="col-perm">{e.permissions}</span>
          </div>
        ))}
        {entries.length === 0 && (
          <div className="dir-empty">{loadingDir ? "加载中…" : "空目录 / 等待连接"}</div>
        )}
      </div>
      <div className="dir-foot">
        {entries.length} 项 · {entries.filter((e) => e.isDir).length} 目录 ·{" "}
        {entries.filter((e) => !e.isDir).length} 文件
      </div>
    </div>
  );
}
