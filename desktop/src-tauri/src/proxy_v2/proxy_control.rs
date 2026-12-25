use super::state::{ProxyStartResult, ProxyV2State};
use proxy_daemon::{
    clean_old_cache, BreakpointRule, ClientCommand, CommandSender, DaemonMessage, HostMapping,
    ProxyAuthConfig, ServerReplayEntry, SslProxyingEntry, SslProxyingMode, ThrottleConfig,
    ThrottlePreset, UpstreamProxyConfig,
};
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

/// 데몬의 초기 동기화를 기다리는 최대 시간
const INITIAL_SYNC_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// 앱이 접속했을 때 데몬이 이미 갖고 있던 목록
#[derive(Default)]
struct DaemonLists {
    breakpoints: Vec<BreakpointRule>,
    server_replay: Vec<ServerReplayEntry>,
}

/// 데몬 접속 직후의 초기 동기화에서 기존 목록을 모아 한 번만 넘겨준다.
///
/// 데몬은 목록이 비어 있으면 보내지 않고, ScriptStatus를 초기 동기화의 마지막 메시지로 보낸다.
struct InitialSyncCollector {
    /// 초기 동기화가 끝나면 비운다.
    pending: std::sync::Mutex<Option<PendingSync>>,
}

struct PendingSync {
    tx: tokio::sync::oneshot::Sender<DaemonLists>,
    lists: DaemonLists,
}

impl InitialSyncCollector {
    fn new() -> (Self, tokio::sync::oneshot::Receiver<DaemonLists>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let collector = Self {
            pending: std::sync::Mutex::new(Some(PendingSync {
                tx,
                lists: DaemonLists::default(),
            })),
        };
        (collector, rx)
    }

    fn observe(&self, msg: &DaemonMessage) {
        let Ok(mut pending) = self.pending.lock() else {
            return;
        };
        match msg {
            DaemonMessage::BreakpointRulesUpdated { rules } => {
                if let Some(pending) = pending.as_mut() {
                    pending.lists.breakpoints = rules.clone();
                }
            }
            DaemonMessage::ServerReplayUpdated { entries } => {
                if let Some(pending) = pending.as_mut() {
                    pending.lists.server_replay = entries.clone();
                }
            }
            DaemonMessage::ScriptStatus { .. } => {
                if let Some(PendingSync { tx, lists }) = pending.take() {
                    let _ = tx.send(lists);
                }
            }
            _ => {}
        }
    }
}

#[tauri::command]
pub(crate) async fn start_proxy_v2<R: Runtime>(
    app: AppHandle<R>,
    proxy: State<'_, ProxyV2State>,
    addr: SocketAddr,
) -> Result<ProxyStartResult, ProxyStartResult> {
    // 가드를 시작 과정 내내 유지하여 동시 start 호출이 DaemonConnection을 중복 생성/누수하는
    // 경쟁을 막는다(과거엔 여기서 drop 후 ensure_daemon 사이에 다른 호출이 끼어들 수 있었다).
    let mut proxy_guard = proxy.lock().await;
    if proxy_guard.is_some() {
        let already_running_message = format!(
            "프록시가 이미 포트 {}에서 실행 중입니다. 시스템 프록시 설정을 127.0.0.1:{}로 변경하세요",
            addr.port(),
            addr.port()
        );
        return Ok(ProxyStartResult {
            status: true,
            message: already_running_message,
        });
    }

    let port = addr.port();
    let host = addr.ip().to_string();

    let (event_tx, mut event_rx) = tokio::sync::mpsc::channel::<DaemonMessage>(2048);

    let app_emitter = app.clone();
    let tray_state: Arc<crate::tray::TrayState> =
        app.state::<Arc<crate::tray::TrayState>>().inner().clone();
    std::thread::Builder::new()
        .name("event-emitter".into())
        .spawn(move || {
            while let Some(msg) = event_rx.blocking_recv() {
                if matches!(msg, DaemonMessage::Event { .. }) {
                    tray_state
                        .transaction_count
                        .fetch_add(1, Ordering::Relaxed);
                }
                let app = app_emitter.clone();
                let _ = app_emitter.run_on_main_thread(move || {
                    match msg {
                        DaemonMessage::Event { data } => {
                            if let Err(e) = app.emit("proxy_event", data) {
                                tracing::warn!("emit proxy_event 실패: {}", e);
                            }
                        }
                        DaemonMessage::WsMessage { data } => {
                            if let Err(e) = app.emit("ws_message", data) {
                                tracing::warn!("emit ws_message 실패: {}", e);
                            }
                        }
                        DaemonMessage::WsConnection { data } => {
                            if let Err(e) = app.emit("ws_connection", data) {
                                tracing::warn!("emit ws_connection 실패: {}", e);
                            }
                        }
                        DaemonMessage::InterceptRulesUpdated { rules } => {
                            if let Err(e) = app.emit("intercept_rules_updated", rules) {
                                tracing::warn!("emit intercept_rules_updated 실패: {}", e);
                            }
                        }
                        DaemonMessage::ScriptLog { level, message } => {
                            if let Err(e) = app.emit(
                                "script_log",
                                serde_json::json!({ "level": level, "message": message }),
                            ) {
                                tracing::warn!("emit script_log 실패: {}", e);
                            }
                        }
                        DaemonMessage::ScriptStatus {
                            active,
                            path,
                            message,
                        } => {
                            if let Err(e) = app.emit(
                                "script_status",
                                serde_json::json!({ "active": active, "path": path, "message": message }),
                            ) {
                                tracing::warn!("emit script_status 실패: {}", e);
                            }
                        }
                        DaemonMessage::ScriptResult { success, error } => {
                            if let Err(e) = app.emit(
                                "script_result",
                                serde_json::json!({ "success": success, "error": error }),
                            ) {
                                tracing::warn!("emit script_result 실패: {}", e);
                            }
                        }
                        DaemonMessage::BreakpointRulesUpdated { rules } => {
                            if let Err(e) = app.emit("breakpoint_rules_updated", rules) {
                                tracing::warn!("emit breakpoint_rules_updated 실패: {}", e);
                            }
                        }
                        DaemonMessage::ServerReplayUpdated { entries } => {
                            if let Err(e) = app.emit("server_replay_updated", entries) {
                                tracing::warn!("emit server_replay_updated 실패: {}", e);
                            }
                        }
                        DaemonMessage::BreakpointHit {
                            id,
                            transaction_id,
                            phase,
                            data,
                        } => {
                            if let Err(e) = app.emit(
                                "breakpoint_hit",
                                serde_json::json!({ "id": id, "transaction_id": transaction_id, "phase": phase, "data": data }),
                            ) {
                                tracing::warn!("emit breakpoint_hit 실패: {}", e);
                            }
                        }
                        DaemonMessage::HostMappingsUpdated { mappings } => {
                            if let Err(e) = app.emit("host_mappings_updated", mappings) {
                                tracing::warn!("emit host_mappings_updated 실패: {}", e);
                            }
                        }
                        DaemonMessage::ReverseProxyRulesUpdated { rules } => {
                            if let Err(e) = app.emit("reverse_proxy_rules_updated", rules) {
                                tracing::warn!("emit reverse_proxy_rules_updated 실패: {}", e);
                            }
                        }
                        DaemonMessage::SslProxyingListUpdated { mode, entries } => {
                            if let Err(e) = app.emit(
                                "ssl_proxying_list_updated",
                                serde_json::json!({ "mode": mode, "entries": entries }),
                            ) {
                                tracing::warn!("emit ssl_proxying_list_updated 실패: {}", e);
                            }
                        }
                        DaemonMessage::DefaultPassthroughDomainsUpdated { entries } => {
                            if let Err(e) = app.emit(
                                "default_passthrough_domains_updated",
                                serde_json::json!({ "entries": entries }),
                            ) {
                                tracing::warn!(
                                    "emit default_passthrough_domains_updated 실패: {}",
                                    e
                                );
                            }
                        }
                        DaemonMessage::TlsPassthroughUpdated { entries } => {
                            if let Err(e) = app.emit("tls_passthrough_updated", entries) {
                                tracing::warn!("emit tls_passthrough_updated 실패: {}", e);
                            }
                        }
                        DaemonMessage::NeverPassthroughDomainsUpdated { entries } => {
                            if let Err(e) =
                                app.emit("never_passthrough_domains_updated", entries)
                            {
                                tracing::warn!(
                                    "emit never_passthrough_domains_updated 실패: {}",
                                    e
                                );
                            }
                        }
                        DaemonMessage::Disconnected { reason } => {
                            tracing::warn!("데몬 연결 끊김: {}", reason);
                            if let Err(e) = app.emit(
                                "daemon_disconnected",
                                serde_json::json!({ "reason": reason }),
                            ) {
                                tracing::warn!("emit daemon_disconnected 실패: {}", e);
                            }
                        }
                        DaemonMessage::Reconnected => {
                            tracing::info!("데몬 재연결 성공");
                            if let Err(e) = app.emit("daemon_reconnected", ()) {
                                tracing::warn!("emit daemon_reconnected 실패: {}", e);
                            }
                        }
                        DaemonMessage::SseEvent { data } => {
                            if let Err(e) = app.emit("sse_event", data) {
                                tracing::warn!("emit sse_event 실패: {}", e);
                            }
                        }
                        DaemonMessage::SseConnection { data } => {
                            if let Err(e) = app.emit("sse_connection", data) {
                                tracing::warn!("emit sse_connection 실패: {}", e);
                            }
                        }
                        DaemonMessage::GraphqlOperation { data } => {
                            if let Err(e) = app.emit("graphql_operation", data) {
                                tracing::warn!("emit graphql_operation 실패: {}", e);
                            }
                        }
                        DaemonMessage::ContractSpecsUpdated { specs } => {
                            if let Err(e) = app.emit("contract_specs_updated", specs) {
                                tracing::warn!("emit contract_specs_updated 실패: {}", e);
                            }
                        }
                        DaemonMessage::ContractSpecLoaded { spec } => {
                            if let Err(e) = app.emit("contract_spec_loaded", spec) {
                                tracing::warn!("emit contract_spec_loaded 실패: {}", e);
                            }
                        }
                        DaemonMessage::ContractSpecError { error } => {
                            if let Err(e) = app.emit("contract_spec_error", error) {
                                tracing::warn!("emit contract_spec_error 실패: {}", e);
                            }
                        }
                        _ => {}
                    }
                });
            }
        })
        .expect("event-emitter 스레드 생성 실패");

    // 접속하면 화면이 데몬의 목록을 받아 저장 파일을 바꾸므로, 저장된 목록은 접속 전에 읽는다.
    let stored_lists = StoredLists::read(&app);
    let (sync_collector, initial_sync) = InitialSyncCollector::new();

    let conn = match proxy_daemon::ensure_daemon(port, &host, move |msg| {
        sync_collector.observe(&msg);
        if let Err(e) = event_tx.try_send(msg) {
            tracing::warn!("이벤트 채널 전송 실패 (백프레셔): {}", e);
        }
    })
    .await
    {
        Ok(conn) => conn,
        Err(e) => {
            let error_msg = format!("Daemon 연결 실패: {}", e);
            tracing::error!("{}", error_msg);
            return Err(ProxyStartResult {
                status: false,
                message: error_msg,
            });
        }
    };

    // 위에서 획득한 가드를 그대로 사용(재락하지 않음) — start 전 구간이 직렬화된다.
    proxy_guard.replace(conn);

    if let Some(ref conn) = *proxy_guard {
        let sender = conn.command_sender();
        sync_stored_settings_to_daemon(&app, &sender).await;
        match tokio::time::timeout(INITIAL_SYNC_TIMEOUT, initial_sync).await {
            Ok(Ok(daemon_lists)) => stored_lists.merge_into_daemon(daemon_lists, &sender).await,
            // 목록 전체를 보내 갱신하므로, 데몬의 현재 목록을 모르는 채로 보내면 덮어쓴다.
            _ => tracing::warn!(
                "브레이크포인트·서버 리플레이 동기화 생략: 데몬의 현재 목록을 받지 못함"
            ),
        }
    }

    let log_path = proxy_daemon::daemon::app_support_dir()
        .map(|d| d.join("daemon.log").display().to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    let success_message = format!(
        "프록시가 포트 {}에서 성공적으로 시작되었습니다. 시스템 프록시 설정을 127.0.0.1:{}로 변경하세요 (로그: {})",
        port, port, log_path
    );

    tracing::info!("{}", success_message);
    Ok(ProxyStartResult {
        status: true,
        message: success_message,
    })
}

fn read_store_state<R: Runtime>(app: &AppHandle<R>, store_name: &str) -> Option<serde_json::Value> {
    let app_data = app.path().app_data_dir().ok()?;
    let store_path = app_data.join(format!("{}.json", store_name));
    let content = std::fs::read_to_string(&store_path).ok()?;
    let store_json: serde_json::Value = serde_json::from_str(&content).ok()?;
    let state_str = store_json.get("state")?.as_str()?;
    let zustand_wrapper: serde_json::Value = serde_json::from_str(state_str).ok()?;
    zustand_wrapper.get("state").cloned()
}

/// 앱에 저장된 서버 리플레이 상태에서 데몬에 올릴 엔트리를 꺼낸다. 꺼져 있으면 비어 있다.
fn enabled_replay_entries(stored: &serde_json::Value) -> Vec<ServerReplayEntry> {
    if !stored
        .get("enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return Vec::new();
    }
    stored
        .get("entries")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

/// 저장된 목록에, 앱이 꺼진 동안 외부(MCP/CLI/TUI)에서 바뀐 데몬의 목록을 합친다.
///
/// 양쪽에 다 있는 항목은 데몬의 것이 더 최신이므로 데몬을 따른다.
fn merge_by_id<T>(stored: Vec<T>, daemon: Vec<T>, id: impl Fn(&T) -> &str) -> Vec<T> {
    let mut merged = stored;
    for item in daemon {
        match merged.iter_mut().find(|m| id(m) == id(&item)) {
            Some(existing) => *existing = item,
            None => merged.push(item),
        }
    }
    merged
}

/// 앱에 저장된 목록 중, 데몬의 기존 목록과 합쳐서 올려야 하는 것
struct StoredLists {
    breakpoints: Vec<BreakpointRule>,
    server_replay: Vec<ServerReplayEntry>,
}

impl StoredLists {
    fn read<R: Runtime>(app: &AppHandle<R>) -> Self {
        Self {
            breakpoints: read_store_state(app, "cheolsu-breakpoint-rules")
                .and_then(|state| serde_json::from_value(state.get("rules")?.clone()).ok())
                .unwrap_or_default(),
            server_replay: read_store_state(app, "cheolsu-server-replay")
                .map(|state| enabled_replay_entries(&state))
                .unwrap_or_default(),
        }
    }

    async fn merge_into_daemon(self, daemon: DaemonLists, sender: &CommandSender) {
        if !self.breakpoints.is_empty() {
            let rules = merge_by_id(self.breakpoints, daemon.breakpoints, |r| &r.id);
            if let Err(e) = sender
                .send_command(&ClientCommand::UpdateBreakpointRules { rules })
                .await
            {
                tracing::warn!("설정 동기화 실패 (BreakpointRules): {}", e);
            }
        }
        if !self.server_replay.is_empty() {
            let entries = merge_by_id(self.server_replay, daemon.server_replay, |e| &e.id);
            if let Err(e) = sender
                .send_command(&ClientCommand::UpdateServerReplay { entries })
                .await
            {
                tracing::warn!("설정 동기화 실패 (ServerReplay): {}", e);
            }
        }
    }
}

async fn sync_stored_settings_to_daemon<R: Runtime>(app: &AppHandle<R>, sender: &CommandSender) {
    if let Some(settings) = read_store_state(app, "cheolsu-app-settings") {
        let no_caching = settings
            .get("quickSettingsNoCaching")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let block_cookies = settings
            .get("quickSettingsBlockCookies")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let no_gzip = settings
            .get("quickSettingsNoGzip")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let block_quic = settings
            .get("quickSettingsBlockQuic")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if let Err(e) = sender
            .send_command(&ClientCommand::UpdateQuickSettings {
                no_caching,
                block_cookies,
                no_gzip,
                block_quic,
            })
            .await
        {
            tracing::warn!("설정 동기화 실패 (QuickSettings): {}", e);
        }

        if let Some(auth) = settings.get("proxyAuthConfig") {
            if let Ok(config) = serde_json::from_value::<ProxyAuthConfig>(auth.clone()) {
                if config.enabled {
                    if let Err(e) = sender
                        .send_command(&ClientCommand::UpdateProxyAuth { config })
                        .await
                    {
                        tracing::warn!("설정 동기화 실패 (ProxyAuth): {}", e);
                    }
                }
            }
        }

        if let Some(throttle_cfg) = settings.get("throttleConfig") {
            let enabled = throttle_cfg
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if enabled {
                let preset = throttle_cfg
                    .get("preset")
                    .and_then(|v| v.as_str())
                    .unwrap_or("none");
                let throttle_config = if preset == "custom" {
                    let dl = throttle_cfg
                        .get("download")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(0);
                    let ul = throttle_cfg
                        .get("upload")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(0);
                    let latency = throttle_cfg
                        .get("latency")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(0);
                    Some(ThrottleConfig {
                        enabled: true,
                        download_rate: if dl > 0 { Some(dl * 1024) } else { None },
                        upload_rate: if ul > 0 { Some(ul * 1024) } else { None },
                        latency_ms: latency,
                    })
                } else {
                    // 명명된 프리셋(gprs/slow3g/fast3g/lte/wifi)도 동일 값으로 매핑한다.
                    // (이 분기가 없으면 named preset이 enabled여도 적용되지 않고 조용히 유실됨)
                    match preset {
                        "gprs" => Some(ThrottlePreset::Gprs.to_config()),
                        "slow3g" => Some(ThrottlePreset::Slow3G.to_config()),
                        "fast3g" => Some(ThrottlePreset::Fast3G.to_config()),
                        "lte" => Some(ThrottlePreset::Lte.to_config()),
                        "wifi" => Some(ThrottlePreset::Wifi.to_config()),
                        _ => None,
                    }
                };
                if let Some(config) = throttle_config {
                    if let Err(e) = sender
                        .send_command(&ClientCommand::UpdateThrottle {
                            config: Some(config),
                        })
                        .await
                    {
                        tracing::warn!("설정 동기화 실패 (Throttle): {}", e);
                    }
                }
            }
        }

        if let Some(strategy) = settings.get("connectionStrategy").and_then(|v| v.as_str()) {
            if let Err(e) = sender
                .send_command(&ClientCommand::UpdateConnectionStrategy {
                    strategy: strategy.to_string(),
                })
                .await
            {
                tracing::warn!("설정 동기화 실패 (ConnectionStrategy): {}", e);
            }
        }

        if let Some(upstream) = settings.get("upstreamProxyConfig") {
            let up_enabled = upstream
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if up_enabled {
                if let Ok(config) = serde_json::from_value::<UpstreamProxyConfig>(upstream.clone())
                {
                    if let Err(e) = sender
                        .send_command(&ClientCommand::UpdateUpstreamProxy {
                            config: Some(config),
                        })
                        .await
                    {
                        tracing::warn!("설정 동기화 실패 (UpstreamProxy): {}", e);
                    }
                }
            }
        }
    }

    if let Some(ssl) = read_store_state(app, "cheolsu-ssl-proxying") {
        let mode: SslProxyingMode = ssl
            .get("mode")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let entries: Vec<SslProxyingEntry> = ssl
            .get("entries")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        if let Err(e) = sender
            .send_command(&ClientCommand::UpdateSslProxyingList { mode, entries })
            .await
        {
            tracing::warn!("설정 동기화 실패 (SslProxyingList): {}", e);
        }

        // 기본 패스스루 도메인 동기화
        // None = 저장된 적 없음(첫 실행) → Rust 기본값 사용
        // Some([]) = 사용자가 의도적으로 모든 도메인 삭제 → 빈 목록 그대로 전달
        let default_passthrough: Vec<SslProxyingEntry> = match ssl
            .get("defaultPassthroughEntries")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
        {
            Some(entries) => entries,
            None => proxy_daemon::default_passthrough_entries(),
        };
        if let Err(e) = sender
            .send_command(&ClientCommand::UpdateDefaultPassthroughDomains {
                entries: default_passthrough,
            })
            .await
        {
            tracing::warn!("설정 동기화 실패 (DefaultPassthroughDomains): {}", e);
        }
    }

    if let Some(hm) = read_store_state(app, "cheolsu-host-mappings") {
        let mappings: Vec<HostMapping> = hm
            .get("hostMappings")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        if !mappings.is_empty() {
            if let Err(e) = sender
                .send_command(&ClientCommand::UpdateHostMappings { mappings })
                .await
            {
                tracing::warn!("설정 동기화 실패 (HostMappings): {}", e);
            }
        }
    }

    tracing::info!("저장된 설정을 데몬에 동기화 완료");
}

#[tauri::command]
pub(crate) async fn stop_proxy_v2(
    proxy: tauri::State<'_, ProxyV2State>,
    tray_state: tauri::State<'_, Arc<crate::tray::TrayState>>,
) -> Result<(), String> {
    let conn = {
        let mut guard = proxy.lock().await;
        guard.take()
    };
    if let Some(conn) = conn {
        conn.disconnect().await;
        tray_state.transaction_count.store(0, Ordering::Relaxed);
        tracing::info!("Daemon 연결 해제 완료");
    } else {
        return Err("프록시가 실행 중이 아닙니다".to_string());
    }

    Ok(())
}

#[tauri::command]
pub(crate) async fn proxy_v2_status(proxy: tauri::State<'_, ProxyV2State>) -> Result<bool, String> {
    Ok(proxy.lock().await.is_some())
}

#[tauri::command]
pub(crate) async fn read_body_file(file_path: String) -> Result<Vec<u8>, String> {
    tokio::task::spawn_blocking(move || {
        std::fs::read(&file_path).map_err(|e| format!("파일 읽기 실패: {} - {}", file_path, e))
    })
    .await
    .map_err(|e| format!("파일 읽기 태스크 실패: {}", e))?
}

#[tauri::command]
pub(crate) async fn clean_old_proxy_cache(days: u64) -> Result<String, String> {
    tokio::task::spawn_blocking(move || match clean_old_cache(days) {
        Ok(_) => Ok(format!(
            "{}일 이상 된 캐시가 성공적으로 정리되었습니다",
            days
        )),
        Err(e) => Err(format!("오래된 캐시 정리 실패: {}", e)),
    })
    .await
    .map_err(|e| format!("캐시 정리 태스크 실패: {}", e))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> ServerReplayEntry {
        ServerReplayEntry {
            id: id.to_string(),
            method: "GET".to_string(),
            url: format!("https://api.test/{id}"),
            status: 200,
            headers: Default::default(),
            body: None,
        }
    }

    fn ids(entries: &[ServerReplayEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.id.as_str()).collect()
    }

    fn script_status() -> DaemonMessage {
        DaemonMessage::ScriptStatus {
            active: false,
            path: None,
            message: String::new(),
        }
    }

    /// 프런트엔드 server-replay-store가 저장하는 형태 그대로 읽어야 한다.
    #[test]
    fn reads_entries_when_stored_replay_is_enabled() {
        let stored = serde_json::json!({
            "entries": [{
                "id": "saved", "method": "GET", "url": "https://api.test/saved",
                "status": 200, "headers": {}
            }],
            "enabled": true
        });
        assert_eq!(ids(&enabled_replay_entries(&stored)), ["saved"]);
    }

    #[test]
    fn ignores_entries_when_stored_replay_is_disabled() {
        let stored = serde_json::json!({
            "entries": [{
                "id": "saved", "method": "GET", "url": "https://api.test/saved",
                "status": 200, "headers": {}
            }],
            "enabled": false
        });
        assert!(enabled_replay_entries(&stored).is_empty());
    }

    fn breakpoint(id: &str, enabled: bool) -> BreakpointRule {
        BreakpointRule {
            id: id.to_string(),
            pattern: "*".to_string(),
            break_on_request: true,
            break_on_response: false,
            enabled,
        }
    }

    #[test]
    fn merge_keeps_items_from_both_sides_and_prefers_daemon() {
        let merged = merge_by_id(
            vec![breakpoint("saved", true), breakpoint("both", true)],
            vec![breakpoint("both", false), breakpoint("external", true)],
            |r| &r.id,
        );
        let result: Vec<_> = merged.iter().map(|r| (r.id.as_str(), r.enabled)).collect();
        assert_eq!(
            result,
            [("saved", true), ("both", false), ("external", true)]
        );
    }

    #[test]
    fn collector_returns_lists_received_before_sync_ends() {
        let (collector, mut rx) = InitialSyncCollector::new();
        collector.observe(&DaemonMessage::BreakpointRulesUpdated {
            rules: vec![breakpoint("bp_0", true)],
        });
        collector.observe(&DaemonMessage::ServerReplayUpdated {
            entries: vec![entry("sr_0")],
        });
        assert!(rx.try_recv().is_err());

        collector.observe(&script_status());
        // 초기 동기화가 끝난 뒤의 변경은 결과에 영향을 주지 않는다.
        collector.observe(&DaemonMessage::ServerReplayUpdated { entries: vec![] });

        let lists = rx.try_recv().unwrap();
        assert_eq!(lists.breakpoints[0].id, "bp_0");
        assert_eq!(ids(&lists.server_replay), ["sr_0"]);
    }

    #[test]
    fn collector_returns_empty_lists_when_daemon_has_none() {
        let (collector, mut rx) = InitialSyncCollector::new();
        collector.observe(&script_status());

        let lists = rx.try_recv().unwrap();
        assert!(lists.breakpoints.is_empty());
        assert!(lists.server_replay.is_empty());
    }
}
