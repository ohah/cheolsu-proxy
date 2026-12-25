use rmcp::{handler::server::wrapper::Parameters, model::*, tool, ErrorData as McpError};

use crate::helpers::op_result_to_mcp;
use crate::params::*;
use crate::server::CheolsuMcpServer;

impl CheolsuMcpServer {
    #[tool(
        description = "Search captured HTTP traffic by host, method, status code, or URL substring. Returns one line per match, most recent first, with transaction ID, method, URL, status, size, and data type; use get_transaction for headers and bodies. Covers the latest 1,000 transactions captured since this server connected or loaded with load_session."
    )]
    pub(crate) async fn search_traffic(
        &self,
        Parameters(p): Parameters<SearchTrafficParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::traffic::search_traffic(&self.ops_ctx(), p))
    }

    #[tool(
        description = "Get the request and response of a specific HTTP transaction, including headers and bodies. Text bodies over 10,000 bytes are truncated and marked as such; for binary bodies only the type is returned."
    )]
    pub(crate) async fn get_transaction(
        &self,
        Parameters(p): Parameters<GetTransactionParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::traffic::get_transaction(&self.ops_ctx(), p))
    }

    #[tool(
        description = "Get captured WebSocket messages, most recent first, optionally filtered by connection URI. Payloads are cut to 200 bytes; use save_session to write them in full to a file."
    )]
    pub(crate) async fn get_websocket_messages(
        &self,
        Parameters(p): Parameters<GetWsMessagesParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::traffic::get_websocket_messages(
            &self.ops_ctx(),
            p,
        ))
    }

    #[tool(
        description = "Compare two captured HTTP transactions (request + response) and show differences. Useful for regression testing and comparing API responses before/after deployment."
    )]
    pub(crate) async fn diff_transactions(
        &self,
        Parameters(p): Parameters<DiffTransactionsParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::traffic::diff_transactions(&self.ops_ctx(), p))
    }

    #[tool(description = "Check proxy daemon status and traffic statistics.")]
    pub(crate) async fn proxy_status(&self) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::traffic::proxy_status(&self.ops_ctx()).await)
    }

    #[tool(
        description = "Clear the HTTP transactions and WebSocket messages held in this server's memory. Does not clear SSE events, and does not affect the desktop app's traffic list."
    )]
    pub(crate) async fn clear_traffic(&self) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::traffic::clear_traffic(&self.ops_ctx()))
    }

    #[tool(
        description = "Generate an OpenAPI 3.0 specification (JSON) from captured HTTP traffic. Automatically infers path parameters, request/response schemas from JSON bodies, and groups endpoints by method. Useful for documenting undocumented APIs."
    )]
    pub(crate) async fn generate_openapi_spec(
        &self,
        Parameters(p): Parameters<GenerateOpenApiParams>,
    ) -> Result<CallToolResult, McpError> {
        op_result_to_mcp(cheolsu_ops::traffic::generate_openapi_spec(
            &self.ops_ctx(),
            p,
        ))
    }
}
