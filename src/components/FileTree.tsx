import { useEffect } from "react";
import { useStore } from "../store";
import type { FileEntry } from "../types";

function TreeNode({ entry, depth }: { entry: FileEntry; depth: number }) {
  const { dirCache, expanded, toggleExpand, navigate, currentPath } = useStore();
  const isExpanded = !!expanded[entry.path];
  const children = (dirCache[entry.path] ?? []).filter((c) => c.isDir);

  return (
    <>
      <div
        className={`tree-node ${currentPath === entry.path ? "active" : ""}`}
        style={{ paddingLeft: 8 + depth * 14 }}
        onClick={() => void navigate(entry.path)}
        title={entry.path}
      >
        <span
          className="tree-arrow"
          onClick={(e) => {
            e.stopPropagation();
            void toggleExpand(entry.path);
          }}
        >
          {isExpanded ? "▾" : "▸"}
        </span>
        <span className="tree-icon">📁</span>
        <span className="tree-name">{entry.name}</span>
      </div>
      {isExpanded &&
        children.map((c) => <TreeNode key={c.path} entry={c} depth={depth + 1} />)}
    </>
  );
}

export function FileTree() {
  const { dirCache, loadDir, activeId } = useStore();
  const root = dirCache["/"] ?? [];

  useEffect(() => {
    if (activeId) void loadDir("/");
  }, [activeId, loadDir]);

  return (
    <div className="filetree">
      <div className="panel-head">
        <span className="panel-title">📂 目录</span>
        <span className="panel-actions">
          <button className="icon-btn" title="刷新" onClick={() => void loadDir("/")}>↻</button>
        </span>
      </div>
      <div className="tree-body">
        {root.filter((e) => e.isDir).map((e) => (
          <TreeNode key={e.path} entry={e} depth={0} />
        ))}
        {root.length === 0 && <div className="tree-empty">等待连接…</div>}
      </div>
    </div>
  );
}
