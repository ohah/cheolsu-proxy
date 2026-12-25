use rmcp::{handler::server::wrapper::Parameters, model::*, tool, ErrorData as McpError};

use crate::helpers::op_result_to_mcp;
use crate::params::*;
use crate::server::CheolsuMcpServer;

impl CheolsuMcpServer {
    #[tool(
        description = "Re-send captured HTTP transactions in order, directly to their servers, repeating any side effects. Provide transaction IDs from search_traffic results. Optionally add delay between requests. Returns status, size, and time for each request, not response bodies."
    )]
    pub(crate) async fn replay_sequence(
        &self,
        Parameters(p): Parameters<ReplaySequenceParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::replay::replay_sequence(&self.ops_ctx(), p).await)
    }

    #[tool(
        description = "Send the same HTTP request repeatedly, directly to the target server, with configurable concurrency and delay. Returns aggregated statistics (success/failure count, avg/min/max time, RPS, status code distribution). Any HTTP response counts as a success, including 4xx and 5xx; a failure means no response."
    )]
    pub(crate) async fn advanced_repeat(
        &self,
        Parameters(p): Parameters<AdvancedRepeatParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::replay::advanced_repeat(p).await)
    }
}
