//! 앱에 저장된 규칙 목록과 데몬의 목록을 맞춘다.
//!
//! 데몬은 접속한 클라이언트에 현재 목록을 보내고, 목록은 항상 전체를 보내 갱신한다. 그래서
//! - 접속 직후 받은 목록을 화면에 그대로 전달하면, 화면이 저장해 둔 목록이 지워진다.
//! - 저장된 목록을 그대로 올리면, 앱이 꺼진 동안 외부(MCP/CLI/TUI)에서 바꾼 항목이 지워진다.
//!
//! 접속 직후의 목록은 화면에 전달하지 않고 모아 두었다가, 저장된 목록과 합쳐서 데몬에 올린다.
//! 화면은 이때 데몬이 돌려주는 변경 알림으로 갱신된다. 재접속도 마찬가지다.

use proxy_daemon::{
    BreakpointRule, ClientCommand, CommandSender, DaemonMessage, HostMapping, InterceptRule,
    ReverseProxyRule, ServerReplayEntry,
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::Mutex;
use tauri::{AppHandle, Runtime};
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

    /// 저장된 목록에 데몬의 목록을 합친다.
    pub(super) fn merged_with(self, daemon: RuleLists) -> Self {
        Self {
            intercept_rules: merge_by_id(self.intercept_rules, daemon.intercept_rules, |r| &r.id),
            host_mappings: merge_by_id(self.host_mappings, daemon.host_mappings, |m| &m.id),
            reverse_proxy_rules: merge_by_id(
                self.reverse_proxy_rules,
                daemon.reverse_proxy_rules,
                |r| &r.id,
            ),
            breakpoint_rules: merge_by_id(self.breakpoint_rules, daemon.breakpoint_rules, |r| {
                &r.id
            }),
            server_replay: merge_by_id(self.server_replay, daemon.server_replay, |e| &e.id),
        }
    }

    /// 비어 있지 않은 목록을 데몬에 올린다. 양쪽 다 비어 있던 목록은 맞출 것이 없다.
    pub(super) async fn send(self, sender: &CommandSender) {
        let mut commands = Vec::new();
        if !self.intercept_rules.is_empty() {
            commands.push(ClientCommand::UpdateInterceptRules {
                rules: self.intercept_rules,
            });
        }
        if !self.host_mappings.is_empty() {
            commands.push(ClientCommand::UpdateHostMappings {
                mappings: self.host_mappings,
            });
        }
        if !self.reverse_proxy_rules.is_empty() {
            commands.push(ClientCommand::UpdateReverseProxyRules {
                rules: self.reverse_proxy_rules,
            });
        }
        if !self.breakpoint_rules.is_empty() {
            commands.push(ClientCommand::UpdateBreakpointRules {
                rules: self.breakpoint_rules,
            });
        }
        if !self.server_replay.is_empty() {
            commands.push(ClientCommand::UpdateServerReplay {
                entries: self.server_replay,
            });
        }
        for command in commands {
            if let Err(e) = sender.send_command(&command).await {
                tracing::warn!("저장된 목록 동기화 실패: {}", e);
            }
        }
    }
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

/// 접속(재접속) 직후 데몬이 보내는 목록을 화면에 전달하지 않고 모은다.
///
/// 데몬은 ScriptStatus를 초기 동기화의 마지막 메시지로 보낸다.
pub(super) struct InitialListCollector {
    /// 초기 동기화 중에만 `Some`
    collecting: Mutex<Option<InitialSync>>,
    tx: mpsc::UnboundedSender<InitialSync>,
}

/// 접속(재접속) 한 번에 데몬이 보낸 초기 상태
#[derive(Default)]
pub(super) struct InitialSync {
    pub(super) lists: RuleLists,
    /// 재접속이면 재시작된 데몬일 수 있어, 목록 외의 저장된 설정도 다시 올려야 한다.
    pub(super) is_reconnect: bool,
}

impl InitialListCollector {
    /// 수신자는 접속할 때마다 그 시점의 데몬 상태를 받는다.
    pub(super) fn new() -> (Self, mpsc::UnboundedReceiver<InitialSync>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let collector = Self {
            collecting: Mutex::new(Some(InitialSync::default())),
            tx,
        };
        (collector, rx)
    }

    /// 화면에 전달할 메시지를 돌려준다. 초기 동기화의 목록이면 모아 두고 `None`을 돌려준다.
    pub(super) fn filter(&self, msg: DaemonMessage) -> Option<DaemonMessage> {
        let mut collecting = self.collecting.lock().unwrap_or_else(|e| e.into_inner());

        if matches!(msg, DaemonMessage::Reconnected) {
            *collecting = Some(InitialSync {
                is_reconnect: true,
                ..Default::default()
            });
            return Some(msg);
        }
        let Some(InitialSync {
            lists,
            is_reconnect,
        }) = collecting.as_mut()
        else {
            return Some(msg);
        };
        match msg {
            DaemonMessage::InterceptRulesUpdated { rules } => lists.intercept_rules = rules,
            DaemonMessage::HostMappingsUpdated { mappings } => lists.host_mappings = mappings,
            DaemonMessage::ReverseProxyRulesUpdated { rules } => lists.reverse_proxy_rules = rules,
            DaemonMessage::BreakpointRulesUpdated { rules } => lists.breakpoint_rules = rules,
            DaemonMessage::ServerReplayUpdated { entries } => lists.server_replay = entries,
            // 재시작된 데몬의 기본값이 저장된 SSL 목록을 지우지 않게 한다. 저장된 설정을 다시 올린다.
            DaemonMessage::SslProxyingListUpdated { .. } if *is_reconnect => {}
            DaemonMessage::ScriptStatus { .. } => {
                if let Some(sync) = collecting.take() {
                    let _ = self.tx.send(sync);
                }
                return Some(msg);
            }
            other => return Some(other),
        }
        None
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
            |m| &m.id,
        );
        let result: Vec<_> = merged.iter().map(|m| (m.id.as_str(), m.enabled)).collect();
        assert_eq!(
            result,
            [("saved", true), ("both", false), ("external", true)]
        );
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
        let (collector, mut rx) = InitialListCollector::new();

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
        let (collector, mut rx) = InitialListCollector::new();
        collector.filter(script_status());
        rx.try_recv().unwrap();

        assert!(collector.filter(mappings_updated(&["later"])).is_some());
        collector.filter(script_status());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn lists_are_collected_again_after_reconnect() {
        let (collector, mut rx) = InitialListCollector::new();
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
