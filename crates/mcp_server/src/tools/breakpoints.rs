use rmcp::{handler::server::wrapper::Parameters, model::*, tool, ErrorData as McpError};

use crate::helpers::op_result_to_mcp;
use crate::params::*;
use crate::server::CheolsuMcpServer;

impl CheolsuMcpServer {
    #[tool(
        description = "List breakpoint rules. Breakpoints pause matching requests/responses for manual inspection and editing. Rules that already existed when this server connected are not shown."
    )]
    pub(crate) async fn list_breakpoints(&self) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::breakpoints::list_breakpoints(&self.ops_ctx()))
    }

    #[tool(
        description = "Add a breakpoint rule. A matching request or response is paused for manual editing and is forwarded unchanged after 60 seconds if nobody resolves it. Paused items appear in the desktop app and the TUI, not in this server. Adding a rule replaces any rules that list_breakpoints does not show."
    )]
    pub(crate) async fn add_breakpoint(
        &self,
        Parameters(p): Parameters<AddBreakpointParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::breakpoints::add_breakpoint(&self.ops_ctx(), p).await)
    }

    #[tool(description = "Remove a breakpoint rule by its ID.")]
    pub(crate) async fn remove_breakpoint(
        &self,
        Parameters(p): Parameters<RemoveBreakpointParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::breakpoints::remove_breakpoint(&self.ops_ctx(), p).await)
    }

    #[tool(
        description = "Not supported over MCP: returns a fixed notice, never the paused items or their IDs. Paused items appear in the desktop app and the TUI."
    )]
    pub(crate) async fn list_pending_breakpoints(&self) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::breakpoints::list_pending_breakpoints())
    }

    #[tool(
        description = "Resolve a paused request or response. Choose an action: 'forward' (pass through as-is), 'modify_and_forward' (edit headers/body/status then forward), 'drop' (discard), or 'abort' (return error). This server cannot look up the ID of a paused item. Success means the command was sent; an unknown or expired ID is not reported."
    )]
    pub(crate) async fn resolve_breakpoint(
        &self,
        Parameters(p): Parameters<ResolveBreakpointParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::breakpoints::resolve_breakpoint(&self.ops_ctx(), p).await)
    }
}
