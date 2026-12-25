use rmcp::{handler::server::wrapper::Parameters, model::*, tool, ErrorData as McpError};

use crate::helpers::op_result_to_mcp;
use crate::params::*;
use crate::server::CheolsuMcpServer;

impl CheolsuMcpServer {
    #[tool(
        description = "List the server replay entries added through this server; entries created elsewhere, such as in the desktop app, are not shown. Requests with the same method and exact URL receive the cached response instead of being forwarded to the upstream server."
    )]
    pub(crate) async fn list_server_replay(&self) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::server_replay::list_server_replay(
            &self.ops_ctx(),
        ))
    }

    #[tool(
        description = "Add a captured transaction to server replay. The response from this transaction will be returned for future requests with the same method and exact URL (query string included) instead of forwarding to the upstream server. Binary response bodies are not stored. Adding an entry replaces any entries that list_server_replay does not show."
    )]
    pub(crate) async fn add_server_replay(
        &self,
        Parameters(p): Parameters<AddServerReplayParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::server_replay::add_server_replay(&self.ops_ctx(), p).await)
    }

    #[tool(description = "Remove a server replay entry by its ID.")]
    pub(crate) async fn remove_server_replay(
        &self,
        Parameters(p): Parameters<RemoveServerReplayParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::server_replay::remove_server_replay(&self.ops_ctx(), p).await)
    }

    #[tool(description = "Clear all server replay entries.")]
    pub(crate) async fn clear_server_replay(&self) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::server_replay::clear_server_replay(&self.ops_ctx()).await)
    }
}
