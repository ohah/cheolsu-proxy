use rmcp::{handler::server::wrapper::Parameters, model::*, tool, ErrorData as McpError};

use crate::helpers::op_result_to_mcp;
use crate::params::*;
use crate::server::CheolsuMcpServer;

impl CheolsuMcpServer {
    #[tool(
        description = "Load a JavaScript/TypeScript script to intercept and modify proxy traffic. Provide either a file path or inline code. Each hook returns an object with an action: cheolsu.onRequest(req) returns forward, modify (with request), or respond (with response); cheolsu.onResponse(req, res) returns forward or modify (with response); cheolsu.onWebSocketMessage(msg) returns forward, modify (with payload and is_binary), or drop; cheolsu.onSSEMessage(event) returns forward or drop. Scripts have console and timers, but no fetch, require, or file access. Success means the script was sent to the proxy; syntax and load errors are not reported back."
    )]
    pub(crate) async fn load_script(
        &self,
        Parameters(p): Parameters<LoadScriptParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::script::load_script(&self.ops_ctx(), p).await)
    }

    #[tool(description = "Unload the currently loaded proxy script.")]
    pub(crate) async fn unload_script(
        &self,
        #[allow(unused_variables)] Parameters(_p): Parameters<UnloadScriptParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::script::unload_script(&self.ops_ctx()).await)
    }
}
