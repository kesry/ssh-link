import { useEffect, useState } from "react";
import { Icon } from "./Icon";
import { emptyHost, type AdbDevice, type AuthMethod, type HostConfig } from "../types";
import { api } from "../api";
import { Dropdown } from "./Dropdown";
import { useStore } from "../store";

const BAUDS = [9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600];

type FieldKey =
  | "adbSerial"
  | "name"
  | "group"
  | "host"
  | "port"
  | "username"
  | "password"
  | "keyPath"
  | "serialPort"
  | "baudRate";

export function HostDialog({
  host,
  presetGroup,
  presetKind,
  onSave,
  onClose,
}: {
  host?: HostConfig;
  presetGroup?: string;
  presetKind?: "ssh" | "serial" | "adb";
  onSave: (host: HostConfig) => void;
  onClose: () => void;
}) {
  const [form, setForm] = useState<HostConfig>(emptyHost());
  const [touched, setTouched] = useState<Record<string, boolean>>({});
  const [submitted, setSubmitted] = useState(false);
  const [ports, setPorts] = useState<string[]>([]);
  const [adbDevices, setAdbDevices] = useState<AdbDevice[]>([]);
  const hosts = useStore((s) => s.hosts);

  useEffect(() => {
    if (host && host.id) {
      setForm({ ...host });
    } else {
      const base = emptyHost();
      if (presetKind) base.kind = presetKind;
      if (presetGroup) base.group = presetGroup;
      setForm(base);
    }
    setTouched({});
    setSubmitted(false);
  }, [host, presetGroup, presetKind]);

  // Auto-detect serial ports for the dropdown.
  useEffect(() => {
    void api.listSerialPorts().then(setPorts).catch(() => setPorts([]));
  }, [form.kind]);

  // Discover adb devices while the ADB form is open.
  useEffect(() => {
    if (form.kind !== "adb") return;
    void api.listAdbDevices().then(setAdbDevices).catch(() => setAdbDevices([]));
  }, [form.kind]);

  const set = <K extends keyof HostConfig>(key: K, value: HostConfig[K]) =>
    setForm((f) => ({ ...f, [key]: value }));

  const setAuth = (auth: AuthMethod) => setForm((f) => ({ ...f, auth }));

  const isSerial = form.kind === "serial";
  const isAdb = form.kind === "adb";
  const isSsh = !isSerial && !isAdb;

  // Existing group names (for the group dropdown), excluding built-ins handled
  // by the tree (they're still valid plain group strings here).
  const groupOptions = Array.from(new Set(hosts.map((h) => h.group.trim()).filter(Boolean))).map(
    (g) => ({ value: g, label: g }),
  );

  // Required fields: name always; host/user for ssh; serialPort for serial.
  // Password may be empty (prompted at connect time); group is optional.
  const errors: Partial<Record<FieldKey, boolean>> = {
    name: !form.name.trim(),
    host: isSsh && !form.host.trim(),
    username: isSsh && !form.username.trim(),
    serialPort: isSerial && !form.serialPort.trim(),
    adbSerial: isAdb && !(form.adbSerial ?? "").trim(),
  };
  const hasErrors = Object.values(errors).some(Boolean);

  const markTouched = (key: FieldKey) => setTouched((t) => ({ ...t, [key]: true }));
  const showError = (key: FieldKey) => (submitted || touched[key]) && errors[key];

  const submit = () => {
    setSubmitted(true);
    if (hasErrors) return;
    const id = form.id || crypto.randomUUID();
    // Serial profiles never carry ssh credentials.
    const clean: HostConfig = isSerial
      ? { ...form, id, auth: { type: "agent" }, host: "", port: 22, username: "" }
      : isAdb
        ? {
            ...form,
            id,
            auth: { type: "agent" },
            host: "",
            port: 22,
            username: "",
            serialPort: (form.adbSerial ?? "").trim(),
          }
        : { ...form, id };
    onSave(clean);
  };

  return (
    <div className="dialog-backdrop" onMouseDown={onClose}>
      <div className="dialog" onMouseDown={(e) => e.stopPropagation()}>
        <header className="dialog-header">
          <h2>{form.id ? "编辑连接" : "新建连接"}</h2>
          <button className="icon-btn" onClick={onClose} title="关闭"><Icon name="close" size={12} /></button>
        </header>

        <div className="dialog-body">
          <div className="field">
            <span>连接类型</span>
            <div className="segmented">
              <button className={isSsh ? "active" : ""} onClick={() => set("kind", "ssh")}>
                SSH
              </button>
              <button className={isSerial ? "active" : ""} onClick={() => set("kind", "serial")}>
                串口
              </button>
              <button className={isAdb ? "active" : ""} onClick={() => set("kind", "adb")}>
                ADB
              </button>
            </div>
          </div>

          <label className={`field ${showError("name") ? "invalid" : ""}`}>
            <span>
              名称 <em>*</em>
            </span>
            <input
              value={form.name}
              onChange={(e) => set("name", e.target.value)}
              onBlur={() => markTouched("name")}
              placeholder="我的服务器"
              autoFocus
            />
            {showError("name") && <small className="field-error">请填写名称</small>}
          </label>

          <label className="field">
            <span>分组（可选）</span>
            <div className="combo-input">
              <input
                value={form.group}
                onChange={(e) => set("group", e.target.value)}
                placeholder="留空则不分组"
              />
              <Dropdown
                value={groupOptions.some((g) => g.value === form.group) ? form.group : ""}
                onChange={(v) => set("group", v)}
                placeholder="选择已有"
                options={groupOptions}
              />
            </div>
          </label>

          {isSsh ? (
            <>
              <div className="field-row">
                <label className={`field ${showError("host") ? "invalid" : ""}`}>
                  <span>
                    主机地址 <em>*</em>
                  </span>
                  <input
                    value={form.host}
                    onChange={(e) => set("host", e.target.value)}
                    onBlur={() => markTouched("host")}
                    placeholder="192.168.1.10"
                  />
                  {showError("host") && <small className="field-error">请填写主机地址</small>}
                </label>
                <label className="field narrow">
                  <span>端口</span>
                  <input
                    type="number"
                    value={form.port}
                    onChange={(e) => set("port", Number(e.target.value) || 22)}
                  />
                </label>
              </div>

              <label className={`field ${showError("username") ? "invalid" : ""}`}>
                <span>
                  用户名 <em>*</em>
                </span>
                <input
                  value={form.username}
                  onChange={(e) => set("username", e.target.value)}
                  onBlur={() => markTouched("username")}
                  placeholder="root"
                />
                {showError("username") && <small className="field-error">请填写用户名</small>}
              </label>

              <div className="field">
                <span>认证方式</span>
                <div className="segmented">
                  {(
                    [
                      ["agent", "SSH 代理"],
                      ["password", "密码"],
                      ["privateKey", "私钥"],
                    ] as const
                  ).map(([value, label]) => (
                    <button
                      key={value}
                      className={form.auth.type === value ? "active" : ""}
                      onClick={() =>
                        setAuth(
                          value === "password"
                            ? { type: "password", password: "" }
                            : value === "privateKey"
                              ? { type: "privateKey", keyPath: "", passphrase: null }
                              : { type: "agent" },
                        )
                      }
                    >
                      {label}
                    </button>
                  ))}
                </div>
              </div>

              {form.auth.type === "password" && (
                <label className="field">
                  <span>密码（可留空，连接时再输入）</span>
                  <input
                    type="password"
                    value={form.auth.password}
                    onChange={(e) => setAuth({ type: "password", password: e.target.value })}
                    placeholder="留空则连接时提示输入"
                  />
                </label>
              )}

              {form.auth.type === "privateKey" && (
                <>
                  <label className="field">
                    <span>私钥路径</span>
                    <input
                      value={form.auth.keyPath}
                      onChange={(e) =>
                        setAuth({
                          type: "privateKey",
                          keyPath: e.target.value,
                          passphrase: form.auth.type === "privateKey" ? form.auth.passphrase : null,
                        })
                      }
                      placeholder="~/.ssh/id_ed25519"
                    />
                  </label>
                  <label className="field">
                    <span>私钥口令（可选）</span>
                    <input
                      type="password"
                      value={
                        form.auth.type === "privateKey" && form.auth.passphrase
                          ? form.auth.passphrase
                          : ""
                      }
                      onChange={(e) =>
                        setAuth({
                          type: "privateKey",
                          keyPath: form.auth.type === "privateKey" ? form.auth.keyPath : "",
                          passphrase: e.target.value || null,
                        })
                      }
                      placeholder="（无）"
                    />
                  </label>
                </>
              )}
            </>
          ) : isAdb ? (
            <>
              <div className="field-row">
                <label className={`field ${showError("adbSerial") ? "invalid" : ""}`}>
                  <span>
                    ADB 设备 <em>*</em>
                  </span>
                  <div className="combo-input">
                    <input
                      value={form.adbSerial ?? ""}
                      onChange={(e) => set("adbSerial", e.target.value)}
                      onBlur={() => markTouched("adbSerial")}
                      placeholder="设备序列号，如 R58M12345AB"
                    />
                    {adbDevices.length > 0 && (
                      <Dropdown
                        value={
                          adbDevices.some((d) => d.serial === (form.adbSerial ?? ""))
                            ? (form.adbSerial ?? "")
                            : ""
                        }
                        onChange={(v) => {
                          const dev = adbDevices.find((d) => d.serial === v);
                          setForm((f) => ({
                            ...f,
                            adbSerial: v,
                            serialPort: v,
                            name: f.name.trim() ? f.name : dev?.model || v,
                          }));
                        }}
                        placeholder="已检测"
                        options={adbDevices.map((d) => ({
                          value: d.serial,
                          label: `${d.model || d.serial} (${d.state})`,
                        }))}
                      />
                    )}
                  </div>
                  {showError("adbSerial") && (
                    <small className="field-error">请选择或填写 ADB 设备</small>
                  )}
                  <small className="field-hint">
                    双击该连接会自动向手机发起 USB 调试授权并进入 adb shell。
                  </small>
                </label>
              </div>
            </>
          ) : (
            <>
              <div className="field-row">
                <label className={`field ${showError("serialPort") ? "invalid" : ""}`}>
                  <span>
                    串口设备 <em>*</em>
                  </span>
                  <div className="combo-input">
                    <input
                      value={form.serialPort}
                      onChange={(e) => set("serialPort", e.target.value)}
                      onBlur={() => markTouched("serialPort")}
                      placeholder="COM3 / /dev/ttyUSB0"
                    />
                    {ports.length > 0 && (
                      <Dropdown
                        value={ports.includes(form.serialPort) ? form.serialPort : ""}
                        onChange={(v) => set("serialPort", v)}
                        placeholder="已检测"
                        options={ports.map((p) => ({ value: p, label: p }))}
                      />
                    )}
                  </div>
                  {showError("serialPort") && <small className="field-error">请填写串口设备</small>}
                </label>
              </div>
              <div className="field-row">
                <label className="field">
                  <span>波特率</span>
                  <div className="combo-input">
                    <input
                      value={form.baudRate}
                      onChange={(e) => set("baudRate", Number(e.target.value) || 115200)}
                    />
                    <Dropdown
                      value={BAUDS.includes(form.baudRate) ? String(form.baudRate) : ""}
                      onChange={(v) => set("baudRate", Number(v))}
                      placeholder="常用"
                      options={BAUDS.map((b) => ({ value: String(b), label: String(b) }))}
                    />
                  </div>
                </label>
              </div>
              <div className="field-row">
                <label className="field narrow">
                  <span>数据位</span>
                  <input
                    type="number"
                    value={form.dataBits}
                    onChange={(e) => set("dataBits", Number(e.target.value) || 8)}
                  />
                </label>
                <label className="field narrow">
                  <span>停止位</span>
                  <input
                    type="number"
                    value={form.stopBits}
                    onChange={(e) => set("stopBits", Number(e.target.value) || 1)}
                  />
                </label>
                <label className="field narrow2">
                  <span>校验</span>
                  <Dropdown
                    value={form.parity}
                    onChange={(v) => set("parity", v)}
                    options={[
                      { value: "none", label: "无" },
                      { value: "odd", label: "奇" },
                      { value: "even", label: "偶" },
                    ]}
                  />
                </label>
              </div>
            </>
          )}

          <label className="field">
            <span>备注</span>
            <textarea
              rows={2}
              value={form.notes}
              onChange={(e) => set("notes", e.target.value)}
              placeholder="可选备注…"
            />
          </label>
        </div>

        <footer className="dialog-footer">
          <button className="btn ghost" onClick={onClose}>
            取消
          </button>
          <button className="btn primary" onClick={submit}>
            保存
          </button>
        </footer>
      </div>
    </div>
  );
}
