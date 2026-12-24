//! Command safety guard + secret redaction.
//!
//! Used by the MCP server for AI-driven commands; the frontend keeps an
//! equivalent rule set (`src/rules.ts`) for commands typed or pasted by the
//! user. The two must stay in sync.
//!
//! The rules are a safety net, not a security boundary: shell syntax is far
//! too flexible for a block list to catch everything. Base64 / hex payloads
//! piped into a shell are decoded and analysed again (up to a small depth), but
//! that is still best effort. That is why a "needs confirmation" command coming
//! from an AI client must be approved by the human user, never from the client.

use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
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

// ---------------------------------------------------------------------------
// Command analysis
// ---------------------------------------------------------------------------

/// Normalise a command for matching: lowercase, drop quoting characters (so
/// `"rm" -rf /` cannot hide a command), collapse whitespace.
fn normalize(cmd: &str) -> String {
    let lower: String = cmd
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '"' | '\'' | '\\'))
        .collect();
    lower.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Shell metacharacters that end one command's argument list.
const SEPARATORS: [char; 5] = [';', '&', '|', '(', ')'];

/// Split into words, keeping shell separators as words of their own so that
/// `cmd1 /etc; cmd2` does not leak one command's targets into the other.
fn tokenize(cmd: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in cmd.char_indices() {
        if c.is_whitespace() || SEPARATORS.contains(&c) {
            if let Some(s) = start.take() {
                out.push(&cmd[s..i]);
            }
            if SEPARATORS.contains(&c) {
                out.push(&cmd[i..i + c.len_utf8()]);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        out.push(&cmd[s..]);
    }
    out
}

fn is_separator(word: &str) -> bool {
    word.chars().count() == 1 && SEPARATORS.contains(&word.chars().next().unwrap_or(' '))
}

/// Last path component of a word (`/sbin/mkfs.ext4` → `mkfs.ext4`).
fn base_name(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// Commands that merely *mention* another command: the word after them is not
/// an invocation (`man mkfs`, `echo reboot`, …).
const MENTION_ONLY: [&str; 11] = [
    "man", "whatis", "apropos", "echo", "printf", "ls", "cat", "which", "whereis", "type",
    "command",
];

/// Whether the word at `i` is where a command starts (not an argument).
fn is_invocation_at(tokens: &[&str], i: usize) -> bool {
    let prev = tokens[i - 1];
    if MENTION_ONLY.contains(&base_name(prev)) {
        return false;
    }
    // Inside `sudo -u www-data rm …` the command follows the wrapper's
    // options and their arguments, so any non-option word of the segment
    // counts as a possible command.
    let mut segment = i;
    while segment > 0 && !is_separator(tokens[segment - 1]) {
        segment -= 1;
    }
    let wrapped = WRAPPERS.contains(&base_name(tokens[segment]));
    is_separator(prev) || WRAPPERS.contains(&base_name(prev)) || wrapped
}

/// Commands that run another command: the word after their options is one too.
const WRAPPERS: [&str; 16] = [
    "sudo", "doas", "env", "nohup", "time", "nice", "exec", "command", "builtin", "xargs",
    "chroot", "watch", "timeout", "setsid", "unshare", "nsenter",
];

/// Positions of the words that invoke `name` (after `sudo`, `&&`, … but not
/// after `man`, `echo`, …).
fn invocations(tokens: &[&str], name: &str) -> Vec<usize> {
    invoked_matching(tokens, |base| base == name)
}

/// Positions of the command words whose name satisfies `predicate`.
fn invoked_matching(tokens: &[&str], predicate: impl Fn(&str) -> bool) -> Vec<usize> {
    let mut out: Vec<usize> = (1..tokens.len())
        .filter(|&i| {
            !is_separator(tokens[i])
                && predicate(base_name(tokens[i]))
                && is_invocation_at(tokens, i)
        })
        .collect();
    if !tokens.is_empty() && !is_separator(tokens[0]) && predicate(base_name(tokens[0])) {
        out.insert(0, 0);
    }
    out
}

/// Whether `words` appear as consecutive words.
fn words_in_row(tokens: &[&str], words: &[&str]) -> bool {
    !words.is_empty() && tokens.windows(words.len()).any(|w| w == words)
}

/// Index of the first operand (non-flag word) after `start`, stopping at a
/// separator. `--` ends the flags.
fn first_operand(tokens: &[&str], start: usize) -> Option<usize> {
    let mut i = start;
    while i < tokens.len() {
        let word = tokens[i];
        if is_separator(word) {
            return None;
        }
        if word == "--" {
            return Some(i + 1);
        }
        if !word.starts_with('-') {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Whether the flags of the command at `start` include a recursive option.
fn flags_are_recursive(tokens: &[&str], start: usize) -> bool {
    let mut i = start;
    while i < tokens.len() {
        let word = tokens[i];
        if is_separator(word) || word == "--" {
            break;
        }
        if !word.starts_with('-') {
            break;
        }
        if let Some(long) = word.strip_prefix("--") {
            if long == "recursive" || long.starts_with("recursive=") {
                return true;
            }
        } else if word.contains('r') {
            return true;
        }
        i += 1;
    }
    false
}

/// First path component of an absolute path (`/usr/local/bin` → `usr`).
fn first_component(path: &str) -> Option<&str> {
    let trimmed = path.trim_start_matches('/');
    let first = trimmed.split('/').next().unwrap_or(trimmed);
    (!first.is_empty()).then_some(first)
}

/// Trees whose removal breaks the system, however deep the path is.
const SYSTEM_TREES: [&str; 10] = [
    "etc", "bin", "sbin", "lib", "lib32", "lib64", "libx32", "usr", "boot", "run",
];
/// Virtual kernel file systems.
const VIRTUAL_TREES: [&str; 3] = ["dev", "proc", "sys"];
/// Trees that are catastrophic only when removed at the top level: deleting a
/// project folder below them is a normal (if risky) operation.
const TOP_LEVEL_TREES: [&str; 6] = ["home", "root", "var", "opt", "srv", "mnt"];

/// What deleting `target` would mean for the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Damage {
    /// The system, or the user's whole home directory, is destroyed.
    System,
    /// A lot of data, but possibly exactly what the user meant to remove.
    Data,
}

/// Classify one deletion target.
fn damage_of(target: &str) -> Option<Damage> {
    let t = target.trim_end_matches('/');
    if t.is_empty() || t == "/*" {
        return Some(Damage::System); // "/", "//", "/*"
    }
    if matches!(t, "~" | "$home" | "${home}") {
        return Some(Damage::System);
    }
    let first = first_component(t)?;
    if SYSTEM_TREES.contains(&first) || VIRTUAL_TREES.contains(&first) {
        return Some(Damage::System);
    }
    // `/home`, `/var` … with nothing (or only `*`) below them.
    let rest = t.trim_start_matches('/').strip_prefix(first).unwrap_or("");
    if TOP_LEVEL_TREES.contains(&first) && (rest.is_empty() || rest == "/*") {
        return Some(Damage::System);
    }
    Some(Damage::Data)
}

/// Whether an `rm` in the command would recursively remove a system tree.
fn rm_wipes_system(tokens: &[&str]) -> bool {
    invocations(tokens, "rm").iter().any(|&i| {
        if !flags_are_recursive(tokens, i + 1) {
            return false;
        }
        let Some(mut j) = first_operand(tokens, i + 1) else {
            return false;
        };
        while j < tokens.len() && !is_separator(tokens[j]) {
            if damage_of(tokens[j]) == Some(Damage::System) {
                return true;
            }
            j += 1;
        }
        false
    })
}

/// Whole disks and partitions (`/dev/sda`, `/dev/nvme0n1p1`, `/dev/mmcblk0`,
/// `/dev/mapper/vg-root`) — never to be written or erased block-wise. Not
/// `/dev/null`, `/dev/zero`, `/dev/stdout` …
fn is_block_device(word: &str) -> bool {
    let Some(rest) = word.strip_prefix("/dev/") else {
        return false;
    };
    if rest.starts_with("disk/") || rest.starts_with("mapper/") {
        return true;
    }
    let name = rest.rsplit('/').next().unwrap_or(rest);
    // Device-name prefixes; the longer ones must be tried first.
    for prefix in ["mmcblk", "xvd", "nvme", "sd", "hd", "vd", "dm", "md"] {
        let Some(tail) = name.strip_prefix(prefix) else {
            continue;
        };
        let is_letter = |c: char| c.is_ascii_alphabetic();
        let is_digit = |c: char| c.is_ascii_digit();
        return match prefix {
            // Whole disks (`sda`) and partitions (`sda1`).
            "sd" | "hd" | "vd" | "xvd" => tail.starts_with(is_letter),
            "dm" => tail.starts_with(|c: char| c == '-' || is_digit(c)),
            _ => tail.starts_with(is_digit),
        };
    }
    false
}

/// Whether the words after `start` (up to a separator) name a block device.
fn operates_on_device(tokens: &[&str], start: usize) -> bool {
    tokens
        .iter()
        .skip(start)
        .take_while(|w| !is_separator(w))
        .any(|w| is_block_device(w))
}

/// Whether `dd` writes onto a block device (`of=/dev/sda`).
fn dd_writes_device(tokens: &[&str]) -> bool {
    tokens
        .iter()
        .any(|w| w.starts_with("of=") && is_block_device(&w[3..]))
}

/// Whether output is redirected onto a block device (`> /dev/sda`).
fn redirect_writes_device(tokens: &[&str]) -> bool {
    tokens.iter().enumerate().any(|(i, w)| {
        if !w.starts_with('>') {
            return false;
        }
        // `>/dev/sda`: the target is glued to the redirect…
        let rest = w.trim_start_matches('>');
        if !rest.is_empty() {
            return is_block_device(rest);
        }
        // …or it is the next word: `> /dev/sda`.
        tokens.get(i + 1).is_some_and(|next| is_block_device(next))
    })
}

/// Whether a `find … -delete` / `-exec rm` runs over `/` or a system tree.
fn find_deletes_system(tokens: &[&str]) -> bool {
    invocations(tokens, "find").iter().any(|&i| {
        let Some(root) = first_operand(tokens, i + 1) else {
            return false;
        };
        if damage_of(tokens[root]) != Some(Damage::System) {
            return false;
        }
        let mut deletes = false;
        for &word in tokens.iter().skip(root + 1) {
            if is_separator(word) {
                break;
            }
            deletes |= word == "-delete" || word == "-exec" || word == "-execdir";
        }
        deletes
    })
}

/// Commands that only ever destroy: formatting and erasing whole devices.
const FORMAT_TOOLS: [&str; 5] = ["mkfs", "mke2fs", "mkswap", "wipefs", "blkdiscard"];

fn is_format_tool(base: &str) -> bool {
    FORMAT_TOOLS
        .iter()
        .any(|t| base == *t || base.starts_with(&format!("{t}.")))
}

fn shuts_down(tokens: &[&str]) -> bool {
    ["shutdown", "reboot", "poweroff", "halt", "telinit"]
        .iter()
        .any(|w| !invocations(tokens, w).is_empty())
        || words_in_row(tokens, &["systemctl", "poweroff"])
        || words_in_row(tokens, &["systemctl", "reboot"])
        || words_in_row(tokens, &["systemctl", "halt"])
        || words_in_row(tokens, &["init", "0"])
}

/// Overwriting system configuration: `> /etc/passwd`, `echo x >> /etc/fstab`.
fn writes_etc(tokens: &[&str]) -> bool {
    tokens.iter().enumerate().any(|(i, w)| {
        let is_redirect = w.chars().all(|c| c == '>');
        let is_glued_redirect = w.starts_with('>');
        (is_glued_redirect && w.contains("/etc/"))
            || (is_redirect
                && tokens
                    .get(i + 1)
                    .is_some_and(|next| next.starts_with("/etc/")))
    })
}

/// How often an encoded payload may be decoded and re-analysed.
const DECODE_DEPTH_LIMIT: u8 = 2;
const MAX_DECODED_CHARS: usize = 4096;

/// Whether the command decodes something (`base64 -d`, `xxd -r`, …).
fn has_decoder(c: &str) -> bool {
    c.contains("base64 -d")
        || c.contains("base64 --decode")
        || c.contains("base64 -i")
        || c.contains("openssl base64 -d")
        || c.contains("openssl enc -base64 -d")
        || c.contains("xxd -r")
}

fn printable_text(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let ok = text
        .chars()
        .all(|c| c == '\n' || c == '\r' || c == '\t' || !c.is_control());
    (ok && !text.trim().is_empty()).then(|| text.to_string())
}

fn decode_base64(word: &str) -> Option<String> {
    if !word
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_'))
    {
        return None;
    }
    let bytes = STANDARD
        .decode(word)
        .or_else(|_| URL_SAFE.decode(word))
        .or_else(|_| URL_SAFE_NO_PAD.decode(word))
        .ok()?;
    printable_text(&bytes)
}

fn decode_hex(word: &str) -> Option<String> {
    if word.len() < 16 || word.len() % 2 != 0 {
        return None;
    }
    if !word.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let bytes: Vec<u8> = (0..word.len())
        .step_by(2)
        .filter_map(|i| u8::from_str_radix(&word[i..i + 2], 16).ok())
        .collect();
    printable_text(&bytes)
}

/// Decode a payload that is itself encoded again (`base64` of `base64`).
fn decode_chain(mut text: String) -> String {
    for _ in 0..2 {
        let candidate = text.trim();
        if candidate.is_empty()
            || candidate.len() > MAX_DECODED_CHARS
            || candidate.chars().any(char::is_whitespace)
        {
            break;
        }
        match decode_base64(candidate) {
            Some(next) => text = next,
            None => break,
        }
    }
    text
}

/// Strings in the command that look like payloads for the decoder it invokes.
fn decoded_payloads(c: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let hex = c.contains("xxd -r");
    for word in c.split_whitespace() {
        let word = word.trim_matches(|ch: char| {
            matches!(
                ch,
                '\'' | '"' | '`' | ';' | '&' | '|' | '(' | ')' | '<' | '>'
            )
        });
        if word.len() < 8 || word.len() > MAX_DECODED_CHARS {
            continue;
        }
        let decoded = decode_base64(word).or_else(|| hex.then(|| decode_hex(word)).flatten());
        if let Some(text) = decoded {
            let text = decode_chain(text);
            if !out.contains(&text) {
                out.push(text);
            }
        }
    }
    out
}

fn risk_rank(level: Risk) -> u8 {
    match level {
        Risk::Safe => 0,
        Risk::Confirm => 1,
        Risk::Block => 2,
    }
}

/// Classify a command line.
pub fn analyze_command(cmd: &str) -> CommandRisk {
    analyze_at_depth(cmd, 0)
}

fn analyze_at_depth(cmd: &str, depth: u8) -> CommandRisk {
    let c = normalize(cmd);
    if c.is_empty() {
        return CommandRisk::safe();
    }

    // `echo cm0gLXJmIC8= | base64 -d | bash`: decode the payload and classify
    // what the shell will actually run. The payload is case-sensitive, so it
    // is taken from the original command, not the lowercased copy.
    if depth < DECODE_DEPTH_LIMIT && has_decoder(&cmd.to_lowercase()) {
        for payload in decoded_payloads(cmd) {
            let risk = analyze_at_depth(&payload, depth + 1);
            if risk_rank(risk.level) > risk_rank(Risk::Safe) {
                return CommandRisk {
                    level: risk.level,
                    reason: format!(
                        "命令会先解码再交给 shell 执行，解码后的内容有风险：{}",
                        risk.reason
                    ),
                };
            }
        }
    }

    let tokens = tokenize(&c);

    // --- absolutely refused ------------------------------------------------
    if rm_wipes_system(&tokens) {
        return CommandRisk::block(
            "命令会删除系统目录、根目录或整个用户主目录（rm -r / …），已拒绝执行",
        );
    }
    if c.contains(":(){:|:&};:") || c.contains(":(){ :|:& };:") {
        return CommandRisk::block("检测到 fork 炸弹，已拒绝执行");
    }
    let formats =
        !invoked_matching(&tokens, is_format_tool).is_empty() || badblocks_runs_write_test(&tokens);
    if formats {
        return CommandRisk::block(
            "命令会格式化或擦除磁盘（mkfs / wipefs / blkdiscard …），已拒绝执行",
        );
    }
    if dd_writes_device(&tokens) {
        return CommandRisk::block("命令会直接覆写磁盘设备（dd of=/dev/…），已拒绝执行");
    }
    if redirect_writes_device(&tokens) {
        return CommandRisk::block("命令会直接覆写磁盘设备（> /dev/…），已拒绝执行");
    }
    // `shred`, `blkdiscard`, `cp x /dev/sda`, `tee /dev/sda` on a real device.
    let touches_device = ["shred", "cp", "tee", "pv"].iter().any(|tool| {
        invocations(&tokens, tool)
            .iter()
            .any(|&i| operates_on_device(&tokens, i + 1))
    }) || invocations(&tokens, "dd")
        .iter()
        .any(|&i| operates_on_device(&tokens, i + 1));
    if touches_device {
        return CommandRisk::block("命令会直接写入磁盘设备，已拒绝执行");
    }
    if find_deletes_system(&tokens) {
        return CommandRisk::block("find -delete 会删除整个系统目录，已拒绝执行");
    }
    if !invoked_matching(&tokens, |b| b == "shred" || b == "blkdiscard").is_empty() {
        return CommandRisk::confirm("shred / blkdiscard 会不可恢复地擦除数据");
    }

    // --- needs explicit confirmation --------------------------------------
    if invocations(&tokens, "rm")
        .iter()
        .any(|&i| flags_are_recursive(&tokens, i + 1))
    {
        return CommandRisk::confirm("这是一个递归删除命令（rm -r），删除后无法恢复");
    }
    if !invocations(&tokens, "rm").is_empty() || words_in_row(&tokens, &["git", "rm"]) {
        return CommandRisk::confirm("包含删除文件的命令（rm），请确认目标无误");
    }
    if !invocations(&tokens, "dd").is_empty() {
        return CommandRisk::confirm("dd 会直接写入块设备/文件，操作不可撤销");
    }
    if shuts_down(&tokens) {
        return CommandRisk::confirm("命令会关机或重启远程主机");
    }
    let chmod = invocations(&tokens, "chmod");
    if chmod.iter().any(|&i| {
        flags_are_recursive(&tokens, i + 1)
            && tokens
                .iter()
                .skip(i + 1)
                .take_while(|w| !is_separator(w))
                .any(|w| matches!(*w, "777" | "000" | "a+rwx" | "a+rwxs"))
    }) {
        return CommandRisk::confirm("命令会递归开放全部权限（chmod -R 777）");
    }
    if invocations(&tokens, "chown")
        .iter()
        .any(|&i| flags_are_recursive(&tokens, i + 1))
    {
        return CommandRisk::confirm("命令会递归变更文件所有者（chown -R）");
    }
    if writes_etc(&tokens) {
        return CommandRisk::confirm("命令会覆盖系统配置目录（/etc）中的文件");
    }
    if !invocations(&tokens, "truncate").is_empty() {
        return CommandRisk::confirm("truncate 会截断文件内容，数据将丢失");
    }
    if ["fdisk", "parted", "sgdisk"]
        .iter()
        .any(|t| !invocations(&tokens, t).is_empty())
    {
        return CommandRisk::confirm("命令会修改磁盘分区表");
    }
    if words_in_row(&tokens, &["docker", "system", "prune"])
        || words_in_row(&tokens, &["docker", "volume", "rm"])
    {
        return CommandRisk::confirm("命令会清理容器数据，可能不可恢复");
    }
    if words_in_row(&tokens, &["crontab", "-r"]) {
        return CommandRisk::confirm("crontab -r 会删除当前用户的全部定时任务");
    }
    if !invocations(&tokens, "git").is_empty() {
        const RISKY_GIT: [&[&str]; 7] = [
            &["reset", "--hard"],
            &["clean", "-f"],
            &["clean", "-fd"],
            &["clean", "-df"],
            &["push", "--force"],
            &["push", "-f"],
            &["checkout", "--", "."],
        ];
        if RISKY_GIT.iter().any(|w| words_in_row(&tokens, w)) {
            return CommandRisk::confirm("该 git 操作会丢弃未提交的改动或改写远端历史");
        }
    }
    if invocations(&tokens, "mv").iter().any(|&i| {
        first_operand(&tokens, i + 1)
            .is_some_and(|op| damage_of(tokens[op]) == Some(Damage::System))
    }) {
        return CommandRisk::confirm("命令会移动系统根目录或关键目录");
    }

    CommandRisk::safe()
}

/// `badblocks` only destroys when it runs a write test (`-w` / `-n`).
fn badblocks_runs_write_test(tokens: &[&str]) -> bool {
    let mut write_test = false;
    for &i in &invocations(tokens, "badblocks") {
        write_test |= tokens
            .iter()
            .skip(i + 1)
            .take_while(|w| !is_separator(w))
            .take_while(|w| w.starts_with('-'))
            .any(|w| w.contains('w') || w.contains('n'));
    }
    write_test
}

// ---------------------------------------------------------------------------
// Redaction
// ---------------------------------------------------------------------------

const MASK: &str = "***[已脱敏]";

/// Redact secrets from text that is about to leave the machine (AI / MCP).
///
/// Best effort: it covers the common shapes (key/value pairs, connection
/// strings, password flags of common tools, well-known token formats), not
/// every possible way a secret can appear.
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

        out.push_str(&mask_line(line, &lower));
        out.push('\n');
    }
    out
}

/// Key names whose value is a secret, in `key=value` / `key: value` form.
const SECRET_KEYS: [&str; 16] = [
    "password",
    "passwd",
    "pwd",
    "pass",
    "secret",
    "token",
    "api_key",
    "apikey",
    "api-key",
    "access_key",
    "secret_key",
    "private_key",
    "passphrase",
    "credential",
    "authorization",
    "cookie",
];

fn mask_line(line: &str, lower: &str) -> String {
    if let Some(masked) = mask_assignment(line, lower) {
        return masked;
    }
    let masked = mask_url_passwords(line);
    let masked = match password_value_range(&masked) {
        Some((start, end)) => replace_range(&masked, start, end),
        None => masked,
    };
    if has_token_shape(lower) {
        return "[已脱敏: 密钥/令牌]".to_string();
    }
    if let Some(masked_hash) = mask_shadow_hash(line) {
        return masked_hash;
    }
    masked
}

/// Mask everything after the first `key=value` / `key: value` on the line.
fn mask_assignment(line: &str, lower: &str) -> Option<String> {
    let mut earliest: Option<usize> = None;
    for key in SECRET_KEYS {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(key) {
            let pos = from + pos;
            let after = &lower[pos + key.len()..];
            let skipped = after.len() - after.trim_start().len();
            let Some(rest) = after[skipped..].strip_prefix(['=', ':']) else {
                from = pos + key.len();
                continue;
            };
            // `rest` starts right after the separator; skip the value's
            // leading spaces so `key: value` keeps its spacing.
            let value_start =
                pos + key.len() + skipped + 1 + (rest.len() - rest.trim_start().len());
            if !rest.trim().is_empty() && earliest.map_or(true, |e| pos < e) {
                earliest = Some(value_start);
            }
            from = pos + key.len();
        }
    }
    earliest.map(|start| format!("{}{MASK}", &line[..start]))
}

/// Mask passwords embedded in URLs: `postgres://user:p4ss@host/db`.
fn mask_url_passwords(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut copied = 0;
    let mut from = 0;
    while let Some(rel) = line[from..].find("://") {
        let scheme = from + rel;
        let authority_start = scheme + 3;
        let authority_end = line[authority_start..]
            .find(|c: char| c == '/' || c == '?' || c == '#' || c.is_whitespace())
            .map(|e| authority_start + e)
            .unwrap_or(line.len());
        let authority = &line[authority_start..authority_end];
        from = authority_end;
        let Some(at) = authority.rfind('@') else {
            continue;
        };
        let Some(colon) = authority[..at].find(':') else {
            continue;
        };
        if colon + 1 == at {
            continue; // empty password
        }
        out.push_str(&line[copied..authority_start + colon + 1]);
        out.push_str(MASK);
        copied = authority_start + at;
    }
    out.push_str(&line[copied..]);
    out
}

/// Byte range of a password passed as a command-line flag, if any.
fn password_value_range(line: &str) -> Option<(usize, usize)> {
    let words: Vec<(usize, &str)> = word_ranges(line)
        .into_iter()
        .map(|(s, e)| (s, &line[s..e]))
        .collect();
    for (idx, &(start, word)) in words.iter().enumerate() {
        let lower = word.to_lowercase();
        // `--password=…`, `--pass=…`, `-Ddb.password=…`
        if let Some(eq) = lower.find('=') {
            let (name, value) = lower.split_at(eq);
            if name.starts_with('-')
                && value.len() > 1
                && SECRET_KEYS.iter().any(|k| name.contains(k))
            {
                return Some((start + eq + 1, start + word.len()));
            }
        }
        // `curl -u user:pass` / `--user user:pass` / `--user=user:pass`
        if lower == "-u" || lower == "--user" || lower.starts_with("--user=") {
            let (value_word, value_start, skip) = match lower.strip_prefix("--user=") {
                Some(_) => (word, start, "--user=".len()),
                None => match words.get(idx + 1) {
                    Some(&(next_start, next)) if !next.starts_with('-') => (next, next_start, 0),
                    _ => continue,
                },
            };
            if let Some(colon) = value_word[skip..].find(':') {
                let from = skip + colon + 1;
                if from < value_word.len() {
                    return Some((value_start + from, value_start + value_word.len()));
                }
            }
        }
        // `sshpass -pX`, `mysql -pX`, `redis-cli -aX`
        // The tool name may be separated from the flag by other flags.
        let tool = (0..idx)
            .rev()
            .map(|p| base_name(&words[p].1.to_lowercase()).to_string())
            .find(|w| !w.starts_with('-'));
        let flag = match tool.as_deref() {
            Some("redis-cli") => "-a",
            Some("sshpass" | "mysql" | "mysqldump" | "mariadb" | "mongosh" | "mongo") => "-p",
            _ => continue,
        };
        if let Some(value) = lower.strip_prefix(flag) {
            if !value.is_empty() {
                return Some((start + flag.len(), start + word.len()));
            }
            if let Some(&(next_start, next)) = words.get(idx + 1) {
                if !next.starts_with('-') && !next.is_empty() {
                    return Some((next_start, next_start + next.len()));
                }
            }
        }
    }
    None
}

/// Whitespace-separated word ranges in a line: `(start, end)` byte offsets.
fn word_ranges(line: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in line.char_indices() {
        if c.is_whitespace() {
            if let Some(s) = start.take() {
                out.push((s, i));
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        out.push((s, line.len()));
    }
    out
}

fn replace_range(text: &str, start: usize, end: usize) -> String {
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..start]);
    out.push_str(MASK);
    out.push_str(&text[end..]);
    out
}

/// Whether the line carries a token in a well-known shape anywhere.
fn has_token_shape(lower: &str) -> bool {
    if lower.contains("bearer ")
        || lower.contains("ghp_")
        || lower.contains("ssh-rsa aaaa")
        || lower.contains("ssh-ed25519 aaaa")
    {
        return true;
    }
    // `AKIA` + 16 uppercase alphanumerics (upper case was lost, digits remain).
    if let Some(i) = lower.find("akia") {
        let tail: Vec<char> = lower[i + 4..].chars().take(16).collect();
        if tail.len() == 16
            && tail.iter().all(|c| c.is_ascii_alphanumeric())
            && tail.iter().any(|c| c.is_ascii_digit())
        {
            return true;
        }
    }
    // OpenAI-style `sk-…`: a long run that mixes letters and digits, so that
    // ordinary words such as `task-1` or `risk-assessment` are left alone.
    let mut from = 0;
    while let Some(rel) = lower[from..].find("sk-") {
        let start = from + rel + 3;
        let run: Vec<char> = lower[start..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        let alnum: Vec<char> = run
            .iter()
            .copied()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        if alnum.len() >= 16
            && alnum.iter().any(|c| c.is_ascii_digit())
            && alnum.iter().any(|c| c.is_ascii_alphabetic())
        {
            return true;
        }
        from = start;
    }
    false
}

/// Mask the hash field of a `/etc/shadow` line (`root:$6$…:…`).
fn mask_shadow_hash(line: &str) -> Option<String> {
    let colon = line.find(':')?;
    let hash = &line[colon + 1..];
    let (kind, _) = hash.strip_prefix('$')?.split_once('$')?;
    if kind.is_empty() || !kind.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let end = colon + 1 + hash.find(':')?;
    Some(replace_range(line, colon + 1, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_removal_of_system_trees_in_any_notation() {
        for cmd in [
            "rm -rf /",
            "rm -rf //",
            "sudo rm -rf /*",
            "\"rm\" -rf /",
            "r\"m\" -rf /",
            "rm -rf /etc",
            "rm -rf /etc/nginx",
            "rm -r /usr/local",
            "rm -rf /home/",
            "rm -rf /usr/",
            "rm --recursive --force /var",
            "rm -rf ~",
            "rm -rf $HOME",
            "rm -rf ${HOME}/",
            "echo ok && rm -rf /boot; ls",
            "rm -rf /dev /proc",
        ] {
            assert_eq!(analyze_command(cmd).level, Risk::Block, "{cmd}");
        }
    }

    #[test]
    fn blocks_other_disk_wiping_commands() {
        for cmd in [
            "find / -delete",
            "find /etc -name '*.conf' -delete",
            "find / -name x -exec rm -rf {} +",
            "mkfs.ext4 /dev/sda1",
            "sudo /sbin/mkfs /dev/sda",
            "wipefs -a /dev/sda",
            "shred -n1 /dev/sda",
            "shred -u /dev/nvme0n1",
            "blkdiscard /dev/sda",
            "dd if=/dev/zero of=/dev/mmcblk0",
            "dd if=x of=/dev/sda bs=1M",
            "cat x > \"/dev/sda\"",
            "echo x >/dev/sda",
            "cp image.iso /dev/sdb",
            "badblocks -w /dev/sda",
            ":(){ :|:& };:",
        ] {
            assert_eq!(analyze_command(cmd).level, Risk::Block, "{cmd}");
        }
    }

    #[test]
    fn asks_before_risky_but_legitimate_commands() {
        for cmd in [
            "rm -rf /tmp/build",
            "rm -rf /var/lib/mysql",
            "rm -rf ./build",
            "rm file.txt",
            "rm -r /home/user/project",
            "dd if=a of=b",
            "reboot",
            "sudo shutdown -h now",
            "systemctl reboot",
            "chmod -R 777 /var/www",
            "chown -R www-data:www-data /var/www",
            "echo x > /etc/passwd",
            "truncate -s 0 app.log",
            "fdisk -l /dev/sda",
            "docker system prune",
            "docker volume rm data",
            "crontab -r",
            "git reset --hard HEAD~1",
            "git push --force",
            "mv / /tmp/x",
            "shred -u secret.txt",
        ] {
            assert_eq!(analyze_command(cmd).level, Risk::Confirm, "{cmd}");
        }
    }

    #[test]
    fn decodes_base64_and_hex_payloads_before_classifying() {
        let danger = STANDARD.encode("rm -rf /");
        for cmd in [
            format!("echo {danger} | base64 -d | bash"),
            format!("printf '{danger}' | base64 --decode | sh"),
            format!("echo {danger} | openssl base64 -d | sh"),
            // Nested encoding is followed a couple of levels deep.
            format!(
                "echo {} | base64 -d | base64 -d | bash",
                STANDARD.encode(&danger)
            ),
        ] {
            assert_eq!(analyze_command(&cmd).level, Risk::Block, "{cmd}");
        }

        let confirm = STANDARD.encode("rm -rf /tmp/build");
        assert_eq!(
            analyze_command(&format!("echo {confirm} | base64 -d | bash")).level,
            Risk::Confirm
        );

        // A payload that decodes to something harmless stays harmless.
        let benign = STANDARD.encode("echo hello");
        assert_eq!(
            analyze_command(&format!("echo {benign} | base64 -d")).level,
            Risk::Safe
        );

        // Hex payloads fed to `xxd -r`.
        let hex = "726d202d7266202f"; // rm -rf /
        assert_eq!(
            analyze_command(&format!("echo {hex} | xxd -r -p | bash")).level,
            Risk::Block
        );
    }

    #[test]
    fn allows_normal_commands() {
        for cmd in [
            "ls -al /tmp",
            "docker ps",
            "df -h",
            "find /var/log -name '*.gz' -delete",
            "useradd bob",
            "grep asphalt /tmp/x",
            "man mkfs",
            "echo rm -rf / is dangerous",
            "cat /etc/passwd",
            "chmod 644 file",
            "chmod -r file",
            "git push",
            "git reset --soft HEAD~1",
            "mysql -u root -h db -e 'select 1'",
        ] {
            assert_eq!(analyze_command(cmd).level, Risk::Safe, "{cmd}");
        }
    }

    #[test]
    fn empty_command_is_safe() {
        assert_eq!(analyze_command("   ").level, Risk::Safe);
    }

    #[test]
    fn redacts_key_value_secrets() {
        let out = redact("password=supersecret\ntoken: abc123\nls -l\nexport PASS=topsecret\n");
        assert!(!out.contains("supersecret"));
        assert!(!out.contains("abc123"));
        assert!(!out.contains("topsecret"));
        assert!(out.contains("ls -l"));
    }

    #[test]
    fn redacts_passwords_in_flags_and_urls() {
        let cases = [
            "mysql -uroot -pS3cret -h db",
            "sshpass -p hunter2 ssh root@h",
            "sshpass -p 'hunter2' ssh root@h",
            "redis-cli -a hunter2 ping",
            "curl -u admin:hunter2 http://x",
            "curl --user admin:hunter2 http://x",
            "mongosh --password=hunter2 mongodb://x",
            "DATABASE_URL=postgres://u:pw@host/db",
            // Built from parts so no key-shaped literal appears in the source.
            &["api_key: sk-", "abcdefghij", "klmnopqrst", "0123456789"].concat(),
            "root:$6$abc$def:19000:0:99999:7:::",
            "Authorization: Bearer abcdefghijklmnop",
        ];
        for line in cases {
            let out = redact(line);
            assert!(
                out.contains(MASK) || out.contains("[已脱敏"),
                "{line} => {out}"
            );
            for secret in [
                "S3cret",
                "hunter2",
                "pw@",
                "abc$def",
                "abcdefghijklmnop",
                "abcdefghijklmnopqrstuvwxyz1234",
            ] {
                assert!(!out.contains(secret), "{line} leaked {secret}: {out}");
            }
        }
    }

    #[test]
    fn keeps_ordinary_lines_intact() {
        let lines = [
            "-rw-r--r-- 1 me me 0 task-1.txt",
            "drwxr-xr-x 2 me me 0 risk-assessment-notes",
            "ls /dev/null",
            "mysql -u root -h db",
            "ssh -p 2222 root@host",
            "cat /etc/hostname",
            "export PATH=/usr/bin:/bin",
        ];
        for line in lines {
            assert_eq!(redact(line), format!("{line}\n"), "{line}");
        }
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
