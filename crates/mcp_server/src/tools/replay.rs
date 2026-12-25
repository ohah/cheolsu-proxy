use rmcp::{handler::server::wrapper::Parameters, model::*, tool, ErrorData as McpError};

use crate::helpers::op_result_to_mcp;
use crate::params::*;
use crate::server::CheolsuMcpServer;

impl CheolsuMcpServer {
    #[tool(
        description = "Send a real HTTP request directly to the target server, bypassing the proxy, so it is not captured and intercept rules do not apply. Repeating a POST, PUT, or DELETE repeats its side effects. TLS certificates are not verified, and text response bodies over 10,000 bytes are truncated."
    )]
    pub(crate) async fn replay_request(
        &self,
        Parameters(p): Parameters<ReplayRequestParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::replay::replay_request(p).await)
    }
}
