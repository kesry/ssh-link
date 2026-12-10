import { useMemo, useRef, useState } from "react";
import type { HostConfig } from "../types";

function groupHosts(hosts: HostConfig[]) {
  const groups = new Map<string, HostConfig[]>();
  for (const h of hosts) {
    const key = h.group || "Ungrouped";
    const list = groups.get(key) ?? [];
    list.push(h);
    groups.set(key, list);
  }
  return [...groups.entries()].sort((a, b) => a[0].localeCompare(b[0]));
}

export function Sidebar({
  hosts,
  onConnect,
  onEdit,
  onDelete,
  onImport,
  onExport,
}: {
  hosts: HostConfig[];
  onConnect: (host: HostConfig) => void;
  onEdit: (host: HostConfig) => void;
  onDelete: (host: HostConfig) => void;
  onImport: (json: string) => void;
  onExport: () => void;
}) {
  const [query, setQuery] = useState("");
  const fileRef = useRef<HTMLInputElement>(null);

  const grouped = useMemo(() => {
    const q = query.trim().toLowerCase();
    const filtered = q
      ? hosts.filter(
          (h) =>
            h.name.toLowerCase().includes(q) ||
            h.host.toLowerCase().includes(q) ||
            h.username.toLowerCase().includes(q) ||
            h.group.toLowerCase().includes(q),
        )
      : hosts;
    return groupHosts(filtered);
  }, [hosts, query]);

  return (
    <aside className="sidebar">
      <div className="sidebar-header">
        <div className="brand">
          <span className="brand-mark">⚡</span>
          <span className="brand-name">ssh-link</span>
        </div>
        <button className="btn primary" onClick={() => onEdit({} as HostConfig)}>
          + New connection
        </button>
      </div>

      <div className="sidebar-search">
        <input
          type="text"
          placeholder="Search hosts…"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
      </div>

      <div className="host-list">
        {grouped.length === 0 && (
          <div className="host-empty">
            {hosts.length === 0 ? "No connections yet." : "No matches."}
          </div>
        )}
        {grouped.map(([group, list]) => (
          <div className="host-group" key={group}>
            <div className="host-group-title">{group}</div>
            {list.map((h) => (
              <div
                className="host-row"
                key={h.id}
                onDoubleClick={() => onConnect(h)}
                title={`${h.username}@${h.host}:${h.port}`}
              >
                <span className="host-icon">🖥️</span>
                <div className="host-meta">
                  <div className="host-name">{h.name}</div>
                  <div className="host-sub">
                    {h.username}@{h.host}:{h.port}
                  </div>
                </div>
                <div className="host-actions">
                  <button
                    className="icon-btn"
                    title="Connect"
                    onClick={() => onConnect(h)}
                  >
                    ▶
                  </button>
                  <button
                    className="icon-btn"
                    title="Edit"
                    onClick={() => onEdit(h)}
                  >
                    ✎
                  </button>
                  <button
                    className="icon-btn danger"
                    title="Delete"
                    onClick={() => onDelete(h)}
                  >
                    🗑
                  </button>
                </div>
              </div>
            ))}
          </div>
        ))}
      </div>

      <div className="sidebar-footer">
        <button className="btn ghost" onClick={() => fileRef.current?.click()}>
          Import
        </button>
        <button className="btn ghost" onClick={onExport}>
          Export
        </button>
        <input
          ref={fileRef}
          type="file"
          accept="application/json,.json"
          style={{ display: "none" }}
          onChange={async (e) => {
            const file = e.target.files?.[0];
            if (!file) return;
            const text = await file.text();
            onImport(text);
            e.target.value = "";
          }}
        />
      </div>
    </aside>
  );
}
