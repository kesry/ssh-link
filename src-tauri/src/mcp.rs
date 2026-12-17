//! MCP 服务已下沉到 ssh-link-core（原生端与 Web 版共用）。
//!
//! 这里只做再导出，保持原有调用路径 `crate::mcp::McpServer` 不变。

pub use ssh_link_core::mcp::McpServer;
