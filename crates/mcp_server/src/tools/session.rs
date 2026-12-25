use rmcp::{handler::server::wrapper::Parameters, model::*, tool, ErrorData as McpError};

use crate::helpers::op_result_to_mcp;
use crate::params::*;
use crate::server::CheolsuMcpServer;

impl CheolsuMcpServer {
    #[tool(
        description = "Save captured HTTP transactions, WebSocket messages, and intercept rules to a .cheolsu session file. Use .cheolsu.gz extension for gzip compression. The optional URL filter applies to HTTP transactions only. SSE events are not saved."
    )]
    pub(crate) async fn save_session(
        &self,
        Parameters(p): Parameters<SaveSessionParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::session::save_session(&self.ops_ctx(), p))
    }

    #[tool(
        description = "Load a session file (.cheolsu, .cheolsu.gz) or import a HAR file (.har) into this server's memory for the search and analysis tools; the desktop app's traffic list does not change. By default replaces the traffic held here; set append=true to add to it. Intercept rules in a session file are also added to the running proxy, and enabled ones take effect immediately."
    )]
    pub(crate) async fn load_session(
        &self,
        Parameters(p): Parameters<LoadSessionParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::session::load_session(&self.ops_ctx(), p).await)
    }
}
