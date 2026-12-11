//! Command safety guard + secret redaction.
//!
//! Shared by the UI (via Tauri commands) and the MCP server so an AI client can
//! never bypass the same rules a human sees.

use serde::Serialize;

/// How dangerous a command is judged to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    /// Harmless, run it.
    Safe,
    /// Destructive but legitimate sometimes — ask the user first.
    Confirm,
    /// Catastrophic / never allowed through automation.
    Block,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommandRisk {
    pub level: Risk,
    /// Human readable explanation shown in the confirmation dialog.
    pub reason: String,
}

impl CommandRisk {
    fn safe() -> Self {
        Self {
            level: Risk::Safe,
            reason: String::new(),
        }
    }
    fn confirm(reason: impl Into<String>) -> Self {
        Self {
            level: Risk::Confirm,
            reason: reason.into(),
        }
    }
    fn block(reason: impl Into<String>) -> Self {
        Self {
            level: Risk::Block,
            reason: reason.into(),
        }
    }
}

/// Normalise a command for matching: lowercase, collapse whitespace.
fn normalize(cmd: &str) -> String {
    let lower = cmd.to_lowercase();
    lower.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Matches `rm -rf /` style commands that would wipe the filesystem root.
fn rm_hits_root(cmd: &str) -> bool {
    let Some(pos) = cmd.find("rm ") else {
        return false;
    };
    let rest = &cmd[pos..];
    // Must be a recursive+force removal in some form.
    let recursive = rest.contains("-rf")
        || rest.contains("-fr")
        || (rest.contains("-r") && rest.contains("-f"))
        || (rest.contains("--recursive") && rest.contains("--force"));
    if !recursive {
        return false;
    }
    // Look at the targets.
    rest.split_whitespace().skip(1).any(|tok| {
        let t = tok.trim_matches(|c| c == '"' || c == '\'');
        t == "/"
            || t == "/*"
            || t == "//"
            || t == "/."
            || t == "/.."
            || t == "/etc"
            || t == "/etc/"
            || t == "/usr"
            || t == "/var"
            || t == "/boot"
            || t == "/home"
            || t == "/root"
            || t == "/opt"
            || t == "/lib"
            || t == "/bin"
    })
}

/// Classify a command line.
pub fn analyze_command(cmd: &str) -> CommandRisk {
    let c = normalize(cmd);
    if c.is_empty() {
        return CommandRisk::safe();
    }

    // --- absolutely refused ------------------------------------------------
    if rm_hits_root(&c) {
        return CommandRisk::block("命令会删除系统根目录或其关键子目录（rm -rf /），已拒绝执行");
    }
    if c.contains(":(){:|:&};:") || c.contains(":(){ :|:& };:") {
        return CommandRisk::block("检测到 fork 炸弹，已拒绝执行");
    }
    if c.contains("mkfs") {
        return CommandRisk::block("命令会格式化文件系统（mkfs），已拒绝执行");
    }
    if c.contains("wipefs") {
        return CommandRisk::block("命令会擦除磁盘分区表（wipefs），已拒绝执行");
    }
    if c.contains("dd ")
        && (c.contains("of=/dev/sd")
            || c.contains("of=/dev/nvme")
            || c.contains("of=/dev/vd")
            || c.contains("of=/dev/hd"))
    {
        return CommandRisk::block("命令会直接覆写磁盘设备（dd of=/dev/…），已拒绝执行");
    }
    if c.contains("> /dev/sd") || c.contains("> /dev/nvme") || c.contains("> /dev/vd") {
        return CommandRisk::block("命令会直接覆写磁盘设备，已拒绝执行");
    }

    // --- needs explicit confirmation --------------------------------------
    if c.contains("rm ")
        && (c.contains("-rf") || c.contains("-fr") || (c.contains("-r") && c.contains("-f")))
    {
        return CommandRisk::confirm("这是一个递归强制删除命令（rm -rf），删除后无法恢复");
    }
    if c.starts_with("rm ") || c.contains(" rm ") || c.contains("&& rm ") || c.contains("; rm ") {
        return CommandRisk::confirm("包含删除文件的命令（rm），请确认目标无误");
    }
    if c.contains("dd ") {
        return CommandRisk::confirm("dd 会直接写入块设备/文件，操作不可撤销");
    }
    if c.contains("shutdown")
        || c.contains("reboot")
        || c.contains("poweroff")
        || c.contains("halt")
    {
        return CommandRisk::confirm("命令会关机或重启远程主机");
    }
    if c.contains("chmod -r 777") || c.contains("chmod 777 -r") {
        return CommandRisk::confirm("命令会递归开放全部权限（chmod -R 777）");
    }
    if c.contains("chown -r") {
        return CommandRisk::confirm("命令会递归变更文件所有者（chown -R）");
    }
    if c.contains("> /etc/") || c.contains(">> /etc/") {
        return CommandRisk::confirm("命令会覆盖系统配置目录（/etc）中的文件");
    }
    if c.contains("truncate") {
        return CommandRisk::confirm("truncate 会截断文件内容，数据将丢失");
    }
    if c.contains("mv /")
        && (c.contains(" /etc")
            || c.contains(" /usr")
            || c.contains(" /var")
            || c.contains(" /boot"))
    {
        return CommandRisk::confirm("命令会移动系统关键目录");
    }
    if c.contains("fdisk") || c.contains("parted") || c.contains("sgdisk") {
        return CommandRisk::confirm("命令会修改磁盘分区表");
    }
    if c.contains("docker system prune") || c.contains("docker volume rm") {
        return CommandRisk::confirm("命令会清理容器数据，可能不可恢复");
    }

    CommandRisk::safe()
}

/// Redact secrets from text that is about to leave the machine (AI / MCP).
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_key_block = false;

    for line in text.lines() {
        let lower = line.to_lowercase();

        // PEM private keys: drop the whole block.
        if lower.contains("-----begin ") && lower.contains("private key") {
            in_key_block = true;
            out.push_str("[已脱敏: 私钥内容]");
            out.push('\n');
            continue;
        }
        if in_key_block {
            if lower.contains("-----end ") {
                in_key_block = false;
            }
            continue;
        }

        let masked = mask_line(line, &lower);
        out.push_str(&masked);
        out.push('\n');
    }
    out
}

fn mask_line(line: &str, lower: &str) -> String {
    // key=value / key: value style secrets.
    const KEYS: [&str; 14] = [
        "password",
        "passwd",
        "pwd",
        "secret",
        "token",
        "api_key",
        "apikey",
        "access_key",
        "secret_key",
        "private_key",
        "passphrase",
        "credential",
        "authorization",
        "cookie",
    ];
    for key in KEYS {
        if let Some(pos) = lower.find(key) {
            // Find a separator after the key.
            let after = &line[pos + key.len()..];
            let sep = after.find(|c| c == '=' || c == ':' || c == ' ');
            if let Some(sep) = sep {
                let head_len = pos + key.len() + sep + 1;
                let head = &line[..head_len];
                let tail = &line[head_len..];
                if !tail.trim().is_empty() {
                    return format!("{head}***[已脱敏]");
                }
            }
        }
    }

    // Bearer tokens and well-known key shapes anywhere in the line.
    if lower.contains("bearer ") {
        return "[已脱敏: bearer token]".to_string();
    }
    if lower.contains("ssh-rsa aaaa")
        || lower.contains("ssh-ed25519 aaaa")
        || lower.contains("aws_secret_access_key")
        || lower.contains("ghp_")
        || lower.contains("sk-")
    {
        return "[已脱敏: 密钥/令牌]".to_string();
    }
    line.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_root_removal() {
        assert_eq!(analyze_command("rm -rf /").level, Risk::Block);
        assert_eq!(analyze_command("sudo rm -rf /*").level, Risk::Block);
        assert_eq!(analyze_command("rm -rf /etc").level, Risk::Block);
    }

    #[test]
    fn asks_for_dangerous_but_valid_commands() {
        assert_eq!(analyze_command("rm -rf /tmp/build").level, Risk::Confirm);
        assert_eq!(analyze_command("dd if=a of=b").level, Risk::Confirm);
        assert_eq!(analyze_command("reboot").level, Risk::Confirm);
    }

    #[test]
    fn allows_normal_commands() {
        assert_eq!(analyze_command("ls -al /tmp").level, Risk::Safe);
        assert_eq!(analyze_command("docker ps").level, Risk::Safe);
        assert_eq!(analyze_command("df -h").level, Risk::Safe);
    }

    #[test]
    fn empty_command_is_safe() {
        assert_eq!(analyze_command("   ").level, Risk::Safe);
    }

    #[test]
    fn redacts_secrets() {
        let out = redact("password=supersecret\ntoken: abc123\nls -l");
        assert!(!out.contains("supersecret"));
        assert!(!out.contains("abc123"));
        assert!(out.contains("ls -l"));
    }

    #[test]
    fn redacts_private_key_blocks() {
        // Assembled from parts: no templating syntax may appear in source.
        let begin = ["-----BEGIN RSA ", "PRIVATE", " KEY-----"].concat();
        let end = ["-----END RSA ", "PRIVATE", " KEY-----"].concat();
        let key = [begin, "\nAAAA\n".to_string(), end].concat();
        let out = redact(&key);
        assert!(!out.contains("AAAA"));
        assert!(out.contains("已脱敏"));
    }
}
