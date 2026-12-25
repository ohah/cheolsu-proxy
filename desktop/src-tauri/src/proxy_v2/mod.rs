mod breakpoint;
mod certificate;
mod cli;
mod contract;
mod diff;
mod intercept;
mod list_sync;
mod log;
mod proto;
mod proxy_control;
mod replay;
mod script;
mod session;
mod settings;
mod state;
mod tls_passthrough;

pub(crate) use breakpoint::{resolve_breakpoint, update_breakpoint_rules};
pub(crate) use certificate::{
    check_ca_installed, get_ca_cert_path, get_cert_download_info, get_custom_ca_status,
    import_custom_ca, import_custom_ca_pkcs12, install_ca_cert, parse_certificate_info,
    remove_custom_ca, uninstall_ca_cert,
};
pub(crate) use cli::{check_cli_installed, get_mcp_server_path, install_cli, uninstall_cli};
pub(crate) use contract::{
    get_contract_specs, load_contract_spec, toggle_contract_spec, unload_contract_spec,
};
pub(crate) use diff::{diff_transaction_pairs, diff_transactions};
pub(crate) use intercept::{update_intercept_rules_v2, ws_inject_message};
pub(crate) use log::{clear_log_file, delete_log_file, get_log_dir, get_log_files, read_log_file};
pub(crate) use proto::{
    create_proto_file_state, decode_grpc_message, list_proto_files, load_proto_files,
    remove_proto_file,
};
pub(crate) use proxy_control::{
    clean_old_proxy_cache, proxy_v2_status, read_body_file, start_proxy_v2, stop_proxy_v2,
};
pub(crate) use replay::{advanced_repeat, replay_request, replay_sequence};
pub(crate) use script::{load_script, unload_script};
pub(crate) use session::{
    autoload_session, autosave_session, export_har_file, generate_openapi_from_transactions,
    import_har_file_cmd, load_session, save_session,
};
pub(crate) use settings::{
    get_default_passthrough_domains, update_client_certificate, update_connection_strategy,
    update_default_passthrough_domains, update_host_mappings, update_proxy_auth,
    update_quick_settings, update_request_client_cert, update_reverse_proxy_rules,
    update_server_replay, update_ssl_proxying_list, update_throttle, update_upstream_proxy,
};
pub(crate) use state::ProxyV2State;
pub(crate) use tls_passthrough::{
    clear_learned_tls_strategies, clear_tls_passthrough, get_learned_tls_strategies,
    get_never_passthrough_domains, get_tls_config_rules, get_tls_passthrough_list,
    remove_tls_passthrough, update_never_passthrough_domains,
};
