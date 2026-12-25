//! 앱에 저장된 규칙 목록과 데몬의 목록을 맞춘다.
//!
//! 데몬은 접속한 클라이언트에 현재 목록을 보내고, 목록은 항상 전체를 보내 갱신한다. 그래서
//! - 접속 직후 받은 목록을 화면에 그대로 전달하면, 화면이 저장해 둔 목록이 지워진다.
//! - 저장된 목록을 그대로 올리면, 앱이 꺼진 동안 외부(MCP/CLI/TUI)에서 바꾼 항목이 지워진다.
//!
//! 접속 직후의 목록은 화면에 전달하지 않고 모아 두었다가, 저장된 목록과 합쳐서 데몬에 올린다.
//! 화면은 이때 데몬이 돌려주는 변경 알림으로 갱신된다. 재접속도 마찬가지다.
//!
//! 저장된 항목이 데몬에 없으면 두 경우가 있다. 데몬이 새로 떠서 비어 있으면 저장된 항목을 올려야
//! 하고, 앱이 연결되지 않은 동안 외부에서 지웠으면 앱에서도 지워야 한다. 이를 구별하려고 마지막으로
//! 접속한 데몬의 ID와 그 데몬에 있던 항목의 ID를 파일에 남긴다([`SyncedIds`]).

use proxy_daemon::{
    BreakpointRule, ClientCommand, CommandSender, DaemonMessage, HostMapping, InterceptRule,
    ReverseProxyRule, ServerReplayEntry,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::mpsc;

use super::proxy_control::read_store_state;

#[derive(Default)]
pub(super) struct RuleLists {
    /// 인터셉트 규칙과 맵 규칙. 앱은 나눠서 저장하지만 데몬에서는 한 목록이다.
    intercept_rules: Vec<InterceptRule>,
    host_mappings: Vec<HostMapping>,
    reverse_proxy_rules: Vec<ReverseProxyRule>,
    breakpoint_rules: Vec<BreakpointRule>,
    server_replay: Vec<ServerReplayEntry>,
}

impl RuleLists {
    pub(super) fn read_stored<R: Runtime>(app: &AppHandle<R>) -> Self {
        let read = |store_name| read_store_state(app, store_name).unwrap_or_default();

        let mut intercept_rules = parse_items(&read("cheolsu-intercept-rules"), "rules");
        intercept_rules.extend(parse_items(&read("cheolsu-map-rules"), "rules"));

        Self {
            intercept_rules,
            host_mappings: parse_items(&read("cheolsu-host-mappings"), "hostMappings"),
            reverse_proxy_rules: parse_items(&read("cheolsu-reverse-proxy"), "rules"),
            breakpoint_rules: parse_items(&read("cheolsu-breakpoint-rules"), "rules"),
            server_replay: enabled_replay_entries(&read("cheolsu-server-replay")),
        }
    }

    /// 저장된 목록에 데몬의 목록을 합쳐, 데몬에 올릴 명령을 만든다.
    ///
    /// 외부에서 모두 지워 합친 결과가 비어도 보낸다. 그래야 화면에서도 지워진다.
    fn merge_commands(self, daemon: RuleLists, synced: &SyncedIds) -> Vec<ClientCommand> {
        let intercept_rules = merge_by_id(
            self.intercept_rules,
            daemon.intercept_rules,
            &synced.intercept_rules,
            |r| &r.id,
        );
        let host_mappings = merge_by_id(
            self.host_mappings,
            daemon.host_mappings,
            &synced.host_mappings,
            |m| &m.id,
        );
        let reverse_proxy_rules = merge_by_id(
            self.reverse_proxy_rules,
            daemon.reverse_proxy_rules,
            &synced.reverse_proxy_rules,
            |r| &r.id,
        );
        let breakpoint_rules = merge_by_id(
            self.breakpoint_rules,
            daemon.breakpoint_rules,
            &synced.breakpoint_rules,
            |r| &r.id,
        );
        let server_replay = merge_by_id(
            self.server_replay,
            daemon.server_replay,
            &synced.server_replay,
            |e| &e.id,
        );

        [
            intercept_rules.map(|rules| ClientCommand::UpdateInterceptRules { rules }),
            host_mappings.map(|mappings| ClientCommand::UpdateHostMappings { mappings }),
            reverse_proxy_rules.map(|rules| ClientCommand::UpdateReverseProxyRules { rules }),
            breakpoint_rules.map(|rules| ClientCommand::UpdateBreakpointRules { rules }),
            server_replay.map(|entries| ClientCommand::UpdateServerReplay { entries }),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

/// 저장된 목록을 데몬의 목록과 합쳐서 데몬에 올린다.
pub(super) async fn sync_lists<R: Runtime>(
    app: &AppHandle<R>,
    sync: InitialSync,
    sender: &CommandSender,
) {
    for command in RuleLists::read_stored(app).merge_commands(sync.lists, &sync.synced_ids) {
        if let Err(e) = sender.send_command(&command).await {
            tracing::warn!("저장된 목록 동기화 실패: {}", e);
        }
    }
}

/// 마지막으로 접속한 데몬과, 그 데몬에 있던 항목의 ID
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct SyncedIds {
    daemon_id: Option<String>,
    intercept_rules: HashSet<String>,
    host_mappings: HashSet<String>,
    reverse_proxy_rules: HashSet<String>,
    breakpoint_rules: HashSet<String>,
    server_replay: HashSet<String>,
}

impl SyncedIds {
    fn new(daemon_id: Option<String>, lists: &RuleLists) -> Self {
        Self {
            daemon_id,
            intercept_rules: collect_ids(&lists.intercept_rules, |r| &r.id),
            host_mappings: collect_ids(&lists.host_mappings, |m| &m.id),
            reverse_proxy_rules: collect_ids(&lists.reverse_proxy_rules, |r| &r.id),
            breakpoint_rules: collect_ids(&lists.breakpoint_rules, |r| &r.id),
            server_replay: collect_ids(&lists.server_replay, |e| &e.id),
        }
    }

    /// 데몬의 목록 변경을 반영하고, 달라졌는지 돌려준다.
    fn update(&mut self, msg: &DaemonMessage) -> bool {
        let (current, new) = match msg {
            DaemonMessage::InterceptRulesUpdated { rules } => {
                (&mut self.intercept_rules, collect_ids(rules, |r| &r.id))
            }
            DaemonMessage::HostMappingsUpdated { mappings } => {
                (&mut self.host_mappings, collect_ids(mappings, |m| &m.id))
            }
            DaemonMessage::ReverseProxyRulesUpdated { rules } => {
                (&mut self.reverse_proxy_rules, collect_ids(rules, |r| &r.id))
            }
            DaemonMessage::BreakpointRulesUpdated { rules } => {
                (&mut self.breakpoint_rules, collect_ids(rules, |r| &r.id))
            }
            DaemonMessage::ServerReplayUpdated { entries } => {
                (&mut self.server_replay, collect_ids(entries, |e| &e.id))
            }
            _ => return false,
        };
        let changed = *current != new;
        *current = new;
        changed
    }
}

fn collect_ids<T>(items: &[T], id: impl Fn(&T) -> &String) -> HashSet<String> {
    items.iter().map(|item| id(item).clone()).collect()
}

/// 저장된 상태의 배열을 항목별로 읽는다. 읽을 수 없는 항목 하나 때문에 나머지를 버리지 않는다.
fn parse_items<T: DeserializeOwned>(state: &Value, key: &str) -> Vec<T> {
    let Some(items) = state.get(key).and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            serde_json::from_value(item.clone())
                .inspect_err(|e| tracing::warn!("저장된 항목을 읽을 수 없음 ({}): {}", key, e))
                .ok()
        })
        .collect()
}

/// 저장된 서버 리플레이 엔트리. 앱에서 꺼 두었으면 데몬에 올릴 것이 없다.
fn enabled_replay_entries(state: &Value) -> Vec<ServerReplayEntry> {
    let enabled = state.get("enabled").and_then(Value::as_bool);
    if enabled == Some(true) {
        parse_items(state, "entries")
    } else {
        Vec::new()
    }
}

/// 저장된 목록과 데몬의 목록을 합친다. 양쪽 다 비어 있으면 맞출 것이 없으므로 `None`이다.
///
/// - 양쪽에 다 있으면 데몬의 것이 더 최신이므로 데몬을 따른다.
/// - 전에 이 데몬에 있었는데(`synced_ids`) 지금 없으면 외부에서 지운 것이므로 버린다.
fn merge_by_id<T>(
    stored: Vec<T>,
    daemon: Vec<T>,
    synced_ids: &HashSet<String>,
    id: impl Fn(&T) -> &String,
) -> Option<Vec<T>> {
    if stored.is_empty() && daemon.is_empty() {
        return None;
    }
    let daemon_ids = collect_ids(&daemon, &id);
    let mut merged: Vec<T> = stored
        .into_iter()
        .filter(|item| daemon_ids.contains(id(item)) || !synced_ids.contains(id(item)))
        .collect();
    for item in daemon {
        match merged.iter_mut().find(|m| id(m) == id(&item)) {
            Some(existing) => *existing = item,
            None => merged.push(item),
        }
    }
    Some(merged)
}

/// 접속(재접속) 직후 데몬이 보내는 목록을 화면에 전달하지 않고 모은다.
///
/// 데몬은 ScriptStatus를 초기 동기화의 마지막 메시지로 보낸다.
pub(super) struct InitialListCollector {
    state: Mutex<CollectorState>,
    tx: mpsc::UnboundedSender<InitialSync>,
    /// [`SyncedIds`]를 남기는 파일
    synced_ids_path: Option<PathBuf>,
}

struct CollectorState {
    /// 초기 동기화 중에만 `Some`
    collecting: Option<InitialSync>,
    synced_ids: SyncedIds,
}

/// 접속(재접속) 한 번에 데몬이 보낸 초기 상태
#[derive(Default)]
pub(super) struct InitialSync {
    daemon_id: Option<String>,
    lists: RuleLists,
    /// 전에도 접속했던 데몬이면 그때 있던 항목의 ID. 처음 접속한 데몬이면 비어 있다.
    synced_ids: SyncedIds,
    /// 재접속이면 재시작된 데몬일 수 있어, 목록 외의 저장된 설정도 다시 올려야 한다.
    pub(super) is_reconnect: bool,
}

impl InitialListCollector {
    /// 수신자는 접속할 때마다 그 시점의 데몬 상태를 받는다.
    pub(super) fn new<R: Runtime>(
        app: &AppHandle<R>,
    ) -> (Self, mpsc::UnboundedReceiver<InitialSync>) {
        let app_data = app.path().app_data_dir().ok();
        Self::with_path(app_data.map(|dir| dir.join("daemon_synced_ids.json")))
    }

    fn with_path(synced_ids_path: Option<PathBuf>) -> (Self, mpsc::UnboundedReceiver<InitialSync>) {
        // 파일이 없거나 읽을 수 없으면 아무것도 버리지 않고 합친다.
        let synced_ids = synced_ids_path
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|content| serde_json::from_str(&content).ok())
            .unwrap_or_default();
        let (tx, rx) = mpsc::unbounded_channel();
        let collector = Self {
            state: Mutex::new(CollectorState {
                collecting: Some(InitialSync::default()),
                synced_ids,
            }),
            tx,
            synced_ids_path,
        };
        (collector, rx)
    }

    /// 화면에 전달할 메시지를 돌려준다. 초기 동기화의 목록이면 모아 두고 `None`을 돌려준다.
    pub(super) fn filter(&self, msg: DaemonMessage) -> Option<DaemonMessage> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());

        if matches!(msg, DaemonMessage::Reconnected) {
            state.collecting = Some(InitialSync {
                is_reconnect: true,
                ..Default::default()
            });
            return Some(msg);
        }
        let Some(sync) = state.collecting.as_mut() else {
            if state.synced_ids.update(&msg) {
                self.save(&state.synced_ids);
            }
            return Some(msg);
        };
        let lists = &mut sync.lists;
        match msg {
            DaemonMessage::Status { ref daemon_id, .. } => {
                sync.daemon_id = daemon_id.clone();
                return Some(msg);
            }
            DaemonMessage::InterceptRulesUpdated { rules } => lists.intercept_rules = rules,
            DaemonMessage::HostMappingsUpdated { mappings } => lists.host_mappings = mappings,
            DaemonMessage::ReverseProxyRulesUpdated { rules } => lists.reverse_proxy_rules = rules,
            DaemonMessage::BreakpointRulesUpdated { rules } => lists.breakpoint_rules = rules,
            DaemonMessage::ServerReplayUpdated { entries } => lists.server_replay = entries,
            // 재시작된 데몬의 기본값이 저장된 SSL 목록을 지우지 않게 한다. 저장된 설정을 다시 올린다.
            DaemonMessage::SslProxyingListUpdated { .. } if sync.is_reconnect => {}
            DaemonMessage::ScriptStatus { .. } => {
                if let Some(mut sync) = state.collecting.take() {
                    let current = SyncedIds::new(sync.daemon_id.clone(), &sync.lists);
                    let previous = std::mem::replace(&mut state.synced_ids, current);
                    self.save(&state.synced_ids);
                    if sync.daemon_id.is_some() && sync.daemon_id == previous.daemon_id {
                        sync.synced_ids = previous;
                    }
                    let _ = self.tx.send(sync);
                }
                return Some(msg);
            }
            other => return Some(other),
        }
        None
    }

    fn save(&self, synced_ids: &SyncedIds) {
        let Some(path) = &self.synced_ids_path else {
            return;
        };
        let content = serde_json::to_string(synced_ids).unwrap_or_default();
        if let Err(e) = std::fs::write(path, content) {
            tracing::warn!("동기화한 항목 ID 저장 실패: {}", e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mapping(id: &str, enabled: bool) -> HostMapping {
        HostMapping {
            id: id.to_string(),
            source_host: format!("{id}.test"),
            source_port: None,
            target_host: "127.0.0.1".to_string(),
            target_port: None,
            enabled,
        }
    }

    fn ids(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    fn status(daemon_id: Option<&str>) -> DaemonMessage {
        DaemonMessage::Status {
            running: true,
            port: 8100,
            protocol_version: 1,
            daemon_id: daemon_id.map(str::to_string),
        }
    }

    /// 데몬에 접속해 초기 동기화를 마친 결과
    fn connect(
        collector: &InitialListCollector,
        rx: &mut mpsc::UnboundedReceiver<InitialSync>,
        daemon_id: Option<&str>,
        mappings: &[&str],
    ) -> InitialSync {
        collector.filter(status(daemon_id));
        collector.filter(mappings_updated(mappings));
        collector.filter(script_status());
        rx.try_recv().unwrap()
    }

    fn mapping_ids(lists: &RuleLists) -> Vec<&str> {
        lists.host_mappings.iter().map(|m| m.id.as_str()).collect()
    }

    fn script_status() -> DaemonMessage {
        DaemonMessage::ScriptStatus {
            active: false,
            path: None,
            message: String::new(),
        }
    }

    fn ssl_list_updated() -> DaemonMessage {
        DaemonMessage::SslProxyingListUpdated {
            mode: Default::default(),
            entries: vec![],
        }
    }

    fn mappings_updated(ids: &[&str]) -> DaemonMessage {
        DaemonMessage::HostMappingsUpdated {
            mappings: ids.iter().map(|id| mapping(id, true)).collect(),
        }
    }

    #[test]
    fn merge_keeps_items_from_both_sides_and_prefers_daemon() {
        let merged = merge_by_id(
            vec![mapping("saved", true), mapping("both", true)],
            vec![mapping("both", false), mapping("external", true)],
            &ids(&["both"]),
            |m| &m.id,
        )
        .unwrap();
        let result: Vec<_> = merged.iter().map(|m| (m.id.as_str(), m.enabled)).collect();
        assert_eq!(
            result,
            [("saved", true), ("both", false), ("external", true)]
        );
    }

    #[test]
    fn merge_drops_items_deleted_from_daemon() {
        let merged = merge_by_id(
            vec![mapping("deleted", true), mapping("added-in-app", true)],
            vec![],
            &ids(&["deleted"]),
            |m| &m.id,
        )
        .unwrap();
        assert_eq!(collect_ids(&merged, |m| &m.id), ids(&["added-in-app"]));
    }

    /// 빈 목록도 보내야 화면에서 지워진다. 양쪽 다 비어 있던 목록은 보내지 않는다.
    #[test]
    fn merge_sends_empty_list_when_everything_was_deleted() {
        let stored = RuleLists {
            host_mappings: vec![mapping("deleted", true)],
            ..Default::default()
        };
        let synced = SyncedIds::new(Some("daemon".to_string()), &stored);

        let commands = stored.merge_commands(RuleLists::default(), &synced);

        assert!(matches!(
            commands.as_slice(),
            [ClientCommand::UpdateHostMappings { mappings }] if mappings.is_empty()
        ));
    }

    #[test]
    fn synced_ids_apply_only_to_the_same_daemon() {
        let (collector, mut rx) = InitialListCollector::with_path(None);
        let first = connect(&collector, &mut rx, Some("a"), &["one"]);
        assert!(first.synced_ids.host_mappings.is_empty());
        collector.filter(mappings_updated(&["one", "two"]));

        collector.filter(DaemonMessage::Reconnected);
        let same = connect(&collector, &mut rx, Some("a"), &["one"]);
        assert_eq!(same.synced_ids.host_mappings, ids(&["one", "two"]));

        // 새로 뜬 데몬이 비어 있는 것은 외부에서 지운 것이 아니다.
        collector.filter(DaemonMessage::Reconnected);
        let restarted = connect(&collector, &mut rx, Some("b"), &[]);
        assert!(restarted.synced_ids.host_mappings.is_empty());
    }

    #[test]
    fn synced_ids_are_ignored_when_daemon_has_no_id() {
        let (collector, mut rx) = InitialListCollector::with_path(None);
        connect(&collector, &mut rx, None, &["one"]);

        collector.filter(DaemonMessage::Reconnected);
        let sync = connect(&collector, &mut rx, None, &[]);
        assert!(sync.synced_ids.host_mappings.is_empty());
    }

    #[test]
    fn synced_ids_survive_app_restart() {
        let path = std::env::temp_dir().join(format!("synced_ids_{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);

        let (collector, mut rx) = InitialListCollector::with_path(Some(path.clone()));
        connect(&collector, &mut rx, Some("a"), &[]);
        collector.filter(mappings_updated(&["one"]));

        let (collector, mut rx) = InitialListCollector::with_path(Some(path.clone()));
        let sync = connect(&collector, &mut rx, Some("a"), &[]);
        let _ = std::fs::remove_file(&path);
        assert_eq!(sync.synced_ids.host_mappings, ids(&["one"]));
    }

    #[test]
    fn parse_items_skips_only_unreadable_items() {
        let state = json!({ "hostMappings": [
            { "id": "broken" },
            {
                "id": "ok", "source_host": "a.test", "source_port": null,
                "target_host": "127.0.0.1", "target_port": null, "enabled": true
            }
        ]});
        let items: Vec<HostMapping> = parse_items(&state, "hostMappings");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "ok");
    }

    /// 프런트엔드 server-replay-store가 저장하는 형태 그대로 읽어야 한다.
    #[test]
    fn replay_entries_are_read_only_when_enabled() {
        let state = |enabled: bool| {
            json!({
                "entries": [{
                    "id": "saved", "method": "GET", "url": "https://api.test/saved",
                    "status": 200, "headers": {}
                }],
                "enabled": enabled
            })
        };
        assert_eq!(enabled_replay_entries(&state(true)).len(), 1);
        assert!(enabled_replay_entries(&state(false)).is_empty());
        assert!(enabled_replay_entries(&Value::Null).is_empty());
    }

    #[test]
    fn initial_lists_are_collected_instead_of_forwarded() {
        let (collector, mut rx) = InitialListCollector::with_path(None);

        // 빈 목록이 화면에 전달되면 저장된 목록이 지워진다.
        assert!(collector
            .filter(DaemonMessage::InterceptRulesUpdated { rules: vec![] })
            .is_none());
        assert!(collector.filter(mappings_updated(&["external"])).is_none());
        assert!(rx.try_recv().is_err());

        assert!(collector.filter(script_status()).is_some());
        let sync = rx.try_recv().unwrap();
        assert_eq!(mapping_ids(&sync.lists), ["external"]);
        assert!(!sync.is_reconnect);
    }

    #[test]
    fn updates_after_initial_sync_are_forwarded() {
        let (collector, mut rx) = InitialListCollector::with_path(None);
        collector.filter(script_status());
        rx.try_recv().unwrap();

        assert!(collector.filter(mappings_updated(&["later"])).is_some());
        collector.filter(script_status());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn lists_are_collected_again_after_reconnect() {
        let (collector, mut rx) = InitialListCollector::with_path(None);
        collector.filter(script_status());
        rx.try_recv().unwrap();

        assert!(collector.filter(DaemonMessage::Reconnected).is_some());
        assert!(collector.filter(mappings_updated(&[])).is_none());
        assert!(collector.filter(ssl_list_updated()).is_none());
        collector.filter(script_status());

        let sync = rx.try_recv().unwrap();
        assert!(sync.lists.host_mappings.is_empty());
        assert!(sync.is_reconnect);
        assert!(collector.filter(ssl_list_updated()).is_some());
    }
}
