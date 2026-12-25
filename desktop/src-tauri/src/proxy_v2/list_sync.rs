//! 앱에 저장된 규칙 목록과 데몬의 목록을 맞춘다.
//!
//! 데몬은 접속한 클라이언트에 현재 목록을 보내고, 목록은 항상 전체를 보내 갱신한다. 그래서
//! - 접속 직후 받은 목록을 화면에 그대로 전달하면, 화면이 저장해 둔 목록이 지워진다.
//! - 저장된 목록을 그대로 올리면, 앱이 꺼진 동안 외부(MCP/CLI/TUI)에서 바꾼 항목이 지워진다.
//!
//! 접속 직후의 목록은 화면에 전달하지 않고 모아 두었다가, 저장된 목록과 합쳐서 데몬에 올린다.
//! 화면은 이때 데몬이 돌려주는 변경 알림으로 갱신된다. 재접속도 마찬가지다.
//!
//! 연결되지 않은 동안 한쪽에서 수정하거나 지운 것은 합칠 때 되돌아가면 안 된다. 어느 쪽에서 바꿨는지
//! 알 수 있도록, 양쪽이 마지막으로 같았던 항목을 데몬 ID와 함께 파일에 남긴다([`SyncedRules`]).
//! 양쪽에서 다 바꿨으면 앱을 따른다.

use proxy_daemon::{
    BreakpointRule, ClientCommand, CommandSender, DaemonMessage, HostMapping, InterceptRule,
    ReverseProxyRule, ServerReplayEntry,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::mpsc;

use super::proxy_control::{read_store_state, sync_stored_settings_to_daemon};

/// 데몬의 목록이 바뀐 뒤 화면이 저장 파일에 기록할 때까지 기다리는 시간
const CONFIRM_DELAY: Duration = Duration::from_millis(500);
/// 기다려도 양쪽 내용이 다르면 다시 확인하는 횟수
const CONFIRM_ATTEMPTS: usize = 10;

trait Item: Clone + PartialEq {
    fn id(&self) -> &str;
}

macro_rules! impl_item {
    ($($item:ty),*) => {
        $(impl Item for $item {
            fn id(&self) -> &str {
                &self.id
            }
        })*
    };
}

impl_item!(
    InterceptRule,
    HostMapping,
    ReverseProxyRule,
    BreakpointRule,
    ServerReplayEntry
);

fn find<'a, T: Item>(items: &'a [T], id: &str) -> Option<&'a T> {
    items.iter().find(|item| item.id() == id)
}

/// 데몬의 목록
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct RuleLists {
    /// 인터셉트 규칙과 맵 규칙. 앱은 나눠서 저장하지만 데몬에서는 한 목록이다.
    intercept_rules: Vec<InterceptRule>,
    host_mappings: Vec<HostMapping>,
    reverse_proxy_rules: Vec<ReverseProxyRule>,
    breakpoint_rules: Vec<BreakpointRule>,
    server_replay: Vec<ServerReplayEntry>,
}

/// 앱 저장 파일에서 읽은 목록
#[derive(Default)]
struct StoredLists {
    intercept_rules: Stored<InterceptRule>,
    host_mappings: Stored<HostMapping>,
    reverse_proxy_rules: Stored<ReverseProxyRule>,
    breakpoint_rules: Stored<BreakpointRule>,
    server_replay: Stored<ServerReplayEntry>,
}

struct Stored<T> {
    items: Vec<T>,
    /// 빠짐없이 읽었는지. 아니면 목록에 없는 항목을 앱에서 지운 것으로 볼 수 없다.
    complete: bool,
}

impl<T> Default for Stored<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            complete: false,
        }
    }
}

impl StoredLists {
    fn read<R: Runtime>(app: &AppHandle<R>) -> Self {
        let read = |store_name| read_store_state(app, store_name).unwrap_or_default();

        let mut intercept_rules = parse_items(&read("cheolsu-intercept-rules"), "rules");
        let map_rules = parse_items(&read("cheolsu-map-rules"), "rules");
        intercept_rules.items.extend(map_rules.items);
        intercept_rules.complete &= map_rules.complete;

        Self {
            intercept_rules,
            host_mappings: parse_items(&read("cheolsu-host-mappings"), "hostMappings"),
            reverse_proxy_rules: parse_items(&read("cheolsu-reverse-proxy"), "rules"),
            breakpoint_rules: parse_items(&read("cheolsu-breakpoint-rules"), "rules"),
            server_replay: enabled_replay_entries(&read("cheolsu-server-replay")),
        }
    }

    /// 데몬의 목록과 합쳐, 데몬에 올릴 명령을 만든다.
    ///
    /// 합친 결과가 비어도 보낸다. 그래야 외부에서 모두 지웠을 때 화면에서도 지워지고, 앱에서 모두
    /// 지웠을 때 데몬에서도 지워진다.
    fn merge_commands(self, daemon: RuleLists, synced: &RuleLists) -> Vec<ClientCommand> {
        let intercept_rules = merge(
            self.intercept_rules,
            daemon.intercept_rules,
            &synced.intercept_rules,
        );
        let host_mappings = merge(
            self.host_mappings,
            daemon.host_mappings,
            &synced.host_mappings,
        );
        let reverse_proxy_rules = merge(
            self.reverse_proxy_rules,
            daemon.reverse_proxy_rules,
            &synced.reverse_proxy_rules,
        );
        let breakpoint_rules = merge(
            self.breakpoint_rules,
            daemon.breakpoint_rules,
            &synced.breakpoint_rules,
        );
        let server_replay = merge(
            self.server_replay,
            daemon.server_replay,
            &synced.server_replay,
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

/// 저장된 상태의 배열을 항목별로 읽는다. 읽을 수 없는 항목 하나 때문에 나머지를 버리지 않는다.
fn parse_items<T: DeserializeOwned>(state: &Value, key: &str) -> Stored<T> {
    let Some(values) = state.get(key).and_then(Value::as_array) else {
        return Stored::default();
    };
    let items: Vec<T> = values
        .iter()
        .filter_map(|value| {
            serde_json::from_value(value.clone())
                .inspect_err(|e| tracing::warn!("저장된 항목을 읽을 수 없음 ({}): {}", key, e))
                .ok()
        })
        .collect();
    Stored {
        complete: items.len() == values.len(),
        items,
    }
}

/// 저장된 서버 리플레이 엔트리. 앱에서 꺼 두었으면 데몬에 올릴 것이 없다.
fn enabled_replay_entries(state: &Value) -> Stored<ServerReplayEntry> {
    match state.get("enabled").and_then(Value::as_bool) {
        Some(true) => parse_items(state, "entries"),
        Some(false) => Stored {
            items: Vec::new(),
            complete: true,
        },
        None => Stored::default(),
    }
}

/// 저장된 목록과 데몬의 목록을 합친다. 양쪽 다 비어 있으면 맞출 것이 없으므로 `None`이다.
///
/// 마지막으로 같았던 내용(`synced`)과 비교해, 앱에서 바꿨으면(수정·삭제) 앱을 따르고 아니면 데몬을
/// 따른다. 비교할 내용이 없으면 양쪽 항목을 모두 남기고, 겹치는 항목은 데몬을 따른다.
fn merge<T: Item>(stored: Stored<T>, mut daemon: Vec<T>, synced: &[T]) -> Option<Vec<T>> {
    if stored.items.is_empty() && daemon.is_empty() {
        return None;
    }
    let mut merged = Vec::new();
    for item in stored.items {
        let in_daemon = (daemon.iter())
            .position(|d| d.id() == item.id())
            .map(|index| daemon.remove(index));
        let last_synced = find(synced, item.id());

        if last_synced.is_some_and(|last| *last != item) {
            merged.push(item); // 앱에서 수정
        } else if let Some(in_daemon) = in_daemon {
            merged.push(in_daemon);
        } else if last_synced.is_none() {
            merged.push(item); // 앱에서 추가
        } // 그 외에는 외부에서 지운 것이다.
    }
    // 데몬에만 남은 항목은 외부에서 추가했거나 앱에서 지운 것이다.
    merged.extend(
        daemon
            .into_iter()
            .filter(|item| !stored.complete || find(synced, item.id()).is_none()),
    );
    Some(merged)
}

/// 데몬의 항목 중 저장된 항목과 내용이 같은 것을 `synced`에 반영한다.
///
/// 내용이 다르거나 저장된 목록에 없으면 전에 같았던 내용을 남긴다. 한쪽에서 바꿨지만 아직 반대쪽에
/// 반영되지 않은 것이다.
fn confirm_items<T: Item>(synced: &[T], stored: &[T], daemon: &[T]) -> Vec<T> {
    daemon
        .iter()
        .filter_map(|item| {
            find(stored, item.id())
                .filter(|stored| *stored == item)
                .or_else(|| find(synced, item.id()))
                .cloned()
        })
        .collect()
}

impl RuleLists {
    /// 데몬의 목록 변경을 반영한다. 목록 변경 메시지가 아니면 `false`를 돌려준다.
    fn update(&mut self, msg: &DaemonMessage) -> bool {
        match msg {
            DaemonMessage::InterceptRulesUpdated { rules } => {
                self.intercept_rules.clone_from(rules)
            }
            DaemonMessage::HostMappingsUpdated { mappings } => {
                self.host_mappings.clone_from(mappings)
            }
            DaemonMessage::ReverseProxyRulesUpdated { rules } => {
                self.reverse_proxy_rules.clone_from(rules)
            }
            DaemonMessage::BreakpointRulesUpdated { rules } => {
                self.breakpoint_rules.clone_from(rules)
            }
            DaemonMessage::ServerReplayUpdated { entries } => {
                self.server_replay.clone_from(entries)
            }
            _ => return false,
        }
        true
    }

    /// 목록마다 [`confirm_items`]를 적용한다.
    fn confirm(&self, stored: &StoredLists, daemon: &RuleLists) -> Self {
        Self {
            intercept_rules: confirm_items(
                &self.intercept_rules,
                &stored.intercept_rules.items,
                &daemon.intercept_rules,
            ),
            host_mappings: confirm_items(
                &self.host_mappings,
                &stored.host_mappings.items,
                &daemon.host_mappings,
            ),
            reverse_proxy_rules: confirm_items(
                &self.reverse_proxy_rules,
                &stored.reverse_proxy_rules.items,
                &daemon.reverse_proxy_rules,
            ),
            breakpoint_rules: confirm_items(
                &self.breakpoint_rules,
                &stored.breakpoint_rules.items,
                &daemon.breakpoint_rules,
            ),
            server_replay: confirm_items(
                &self.server_replay,
                &stored.server_replay.items,
                &daemon.server_replay,
            ),
        }
    }
}

/// 앱 저장 파일과 데몬의 내용이 같은 것을 확인한 항목
///
/// 데몬에 있었다는 것만으로는 부족하다. 화면이 변경 알림을 놓쳐 저장하지 못한 외부의 변경을, 앱에서
/// 바꾼 것으로 잘못 보게 된다.
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct SyncedRules {
    /// 규칙 목록은 데몬이 종료되면 사라지므로, 같은 데몬일 때만 쓸 수 있다.
    daemon_id: Option<String>,
    lists: RuleLists,
}

/// 접속(재접속) 한 번에 데몬이 보낸 초기 상태
#[derive(Default)]
struct InitialSync {
    daemon_id: Option<String>,
    lists: RuleLists,
    /// 전에도 접속했던 데몬이면 마지막으로 양쪽이 같았던 항목. 처음 접속한 데몬이면 비어 있다.
    synced: RuleLists,
    /// 재접속이면 재시작된 데몬일 수 있어, 목록 외의 저장된 설정도 다시 올려야 한다.
    is_reconnect: bool,
}

enum ListEvent {
    Connected(InitialSync),
    /// 접속한 뒤 데몬의 목록이 바뀌었다.
    Changed,
}

struct SyncState {
    /// 초기 동기화 중에만 `Some`
    collecting: Option<InitialSync>,
    /// 데몬의 지금 목록
    daemon_lists: RuleLists,
    synced: SyncedRules,
    /// `synced`를 남기는 파일
    synced_path: Option<PathBuf>,
}

impl SyncState {
    fn set_synced(&mut self, synced: SyncedRules) {
        if self.synced == synced {
            return;
        }
        self.synced = synced;
        let Some(path) = &self.synced_path else {
            return;
        };
        let content = serde_json::to_string(&self.synced).unwrap_or_default();
        if let Err(e) = std::fs::write(path, content) {
            tracing::warn!("동기화한 규칙 저장 실패: {}", e);
        }
    }

    fn confirm(&mut self, stored: &StoredLists) {
        self.set_synced(SyncedRules {
            daemon_id: self.synced.daemon_id.clone(),
            lists: self.synced.lists.confirm(stored, &self.daemon_lists),
        });
    }
}

fn lock(state: &Mutex<SyncState>) -> MutexGuard<'_, SyncState> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// 데몬 메시지를 받는 쪽([`InitialListCollector`])과 목록을 맞추는 쪽([`ListSync`])을 만든다.
pub(super) fn list_sync<R: Runtime>(app: &AppHandle<R>) -> (InitialListCollector, ListSync) {
    let app_data = app.path().app_data_dir().ok();
    list_sync_with_path(app_data.map(|dir| dir.join("daemon_synced_rules.json")))
}

fn list_sync_with_path(synced_path: Option<PathBuf>) -> (InitialListCollector, ListSync) {
    // 파일이 없거나 읽을 수 없으면 아무것도 지우지 않고 합친다.
    let synced = synced_path
        .as_ref()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|content| serde_json::from_str(&content).ok())
        .unwrap_or_default();
    let state = Arc::new(Mutex::new(SyncState {
        collecting: Some(InitialSync::default()),
        daemon_lists: RuleLists::default(),
        synced,
        synced_path,
    }));
    let (tx, rx) = mpsc::unbounded_channel();
    let collector = InitialListCollector {
        state: state.clone(),
        tx,
    };
    (collector, ListSync { state, rx })
}

/// 접속(재접속) 직후 데몬이 보내는 목록을 화면에 전달하지 않고 모은다.
///
/// 데몬은 ScriptStatus를 초기 동기화의 마지막 메시지로 보낸다.
pub(super) struct InitialListCollector {
    state: Arc<Mutex<SyncState>>,
    tx: mpsc::UnboundedSender<ListEvent>,
}

impl InitialListCollector {
    /// 화면에 전달할 메시지를 돌려준다. 초기 동기화의 목록이면 모아 두고 `None`을 돌려준다.
    pub(super) fn filter(&self, msg: DaemonMessage) -> Option<DaemonMessage> {
        let mut state = lock(&self.state);

        if matches!(msg, DaemonMessage::Reconnected) {
            state.collecting = Some(InitialSync {
                is_reconnect: true,
                ..Default::default()
            });
            return Some(msg);
        }
        let Some(sync) = state.collecting.as_mut() else {
            if state.daemon_lists.update(&msg) {
                // 데몬에서 없어진 항목은 바로 뺀다. 나머지는 앱에 저장된 것을 확인한 뒤에 반영한다.
                state.confirm(&StoredLists::default());
                let _ = self.tx.send(ListEvent::Changed);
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
                    state.daemon_lists = sync.lists.clone();
                    if sync.daemon_id.is_none() || sync.daemon_id != state.synced.daemon_id {
                        state.set_synced(SyncedRules {
                            daemon_id: sync.daemon_id.clone(),
                            lists: RuleLists::default(),
                        });
                    }
                    sync.synced = state.synced.lists.clone();
                    let _ = self.tx.send(ListEvent::Connected(sync));
                }
                return Some(msg);
            }
            other => return Some(other),
        }
        None
    }
}

/// 접속할 때마다 저장된 목록을 데몬의 목록과 맞춘다.
pub(super) struct ListSync {
    state: Arc<Mutex<SyncState>>,
    rx: mpsc::UnboundedReceiver<ListEvent>,
}

impl ListSync {
    /// 연결을 끊어 [`InitialListCollector`]가 사라지면 끝난다.
    pub(super) async fn run<R: Runtime>(mut self, app: AppHandle<R>, sender: CommandSender) {
        while let Some(event) = self.rx.recv().await {
            self.handle(event, &app, &sender).await;

            // 변경이 잦아들면 양쪽 내용을 확인한다. 화면이 아직 저장하지 못했으면 다시 확인한다.
            for _ in 0..CONFIRM_ATTEMPTS {
                while let Ok(Some(event)) =
                    tokio::time::timeout(CONFIRM_DELAY, self.rx.recv()).await
                {
                    self.handle(event, &app, &sender).await;
                }
                if self.confirm(&StoredLists::read(&app)) {
                    break;
                }
            }
        }
    }

    async fn handle<R: Runtime>(
        &self,
        event: ListEvent,
        app: &AppHandle<R>,
        sender: &CommandSender,
    ) {
        let ListEvent::Connected(sync) = event else {
            return;
        };
        if sync.is_reconnect {
            sync_stored_settings_to_daemon(app, sender).await;
        }
        for command in StoredLists::read(app).merge_commands(sync.lists, &sync.synced) {
            if let Err(e) = sender.send_command(&command).await {
                tracing::warn!("저장된 목록 동기화 실패: {}", e);
            }
        }
    }

    /// 앱 저장 파일과 데몬의 내용이 같은 항목을 기록하고, 데몬의 지금 내용이 모두 기록됐는지 돌려준다.
    fn confirm(&self, stored: &StoredLists) -> bool {
        let mut state = lock(&self.state);
        state.confirm(stored);
        state.synced.lists == state.daemon_lists
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `target`은 어느 쪽에서 바꾼 내용인지 나타낸다.
    fn mapping(id: &str, target: &str) -> HostMapping {
        HostMapping {
            id: id.to_string(),
            source_host: format!("{id}.test"),
            source_port: None,
            target_host: target.to_string(),
            target_port: None,
            enabled: true,
        }
    }

    fn mappings(items: &[(&str, &str)]) -> Vec<HostMapping> {
        items
            .iter()
            .map(|(id, target)| mapping(id, target))
            .collect()
    }

    fn stored(items: &[(&str, &str)]) -> Stored<HostMapping> {
        Stored {
            items: mappings(items),
            complete: true,
        }
    }

    fn stored_lists(items: &[(&str, &str)]) -> StoredLists {
        StoredLists {
            host_mappings: stored(items),
            ..Default::default()
        }
    }

    fn rule_lists(items: &[(&str, &str)]) -> RuleLists {
        RuleLists {
            host_mappings: mappings(items),
            ..Default::default()
        }
    }

    fn status(daemon_id: Option<&str>) -> DaemonMessage {
        DaemonMessage::Status {
            running: true,
            port: 8100,
            protocol_version: 1,
            daemon_id: daemon_id.map(str::to_string),
        }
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

    fn mappings_updated(items: &[(&str, &str)]) -> DaemonMessage {
        DaemonMessage::HostMappingsUpdated {
            mappings: mappings(items),
        }
    }

    /// 데몬에 접속해 초기 동기화를 마친 결과
    fn connect(
        (collector, list_sync): &mut (InitialListCollector, ListSync),
        daemon_id: Option<&str>,
        daemon_mappings: &[(&str, &str)],
    ) -> InitialSync {
        collector.filter(status(daemon_id));
        collector.filter(mappings_updated(daemon_mappings));
        collector.filter(script_status());
        next_connection(list_sync).expect("접속 이벤트가 없음")
    }

    fn next_connection(list_sync: &mut ListSync) -> Option<InitialSync> {
        while let Ok(event) = list_sync.rx.try_recv() {
            if let ListEvent::Connected(sync) = event {
                return Some(sync);
            }
        }
        None
    }

    #[test]
    fn merge_without_history_keeps_both_sides_and_prefers_daemon() {
        let merged = merge(
            stored(&[("saved", "app"), ("both", "app")]),
            mappings(&[("both", "daemon"), ("external", "daemon")]),
            &[],
        );
        assert_eq!(
            merged,
            Some(mappings(&[
                ("saved", "app"),
                ("both", "daemon"),
                ("external", "daemon")
            ]))
        );
    }

    #[test]
    fn merge_follows_the_side_that_changed() {
        let merged = merge(
            stored(&[
                ("edited-in-app", "app"),
                ("edited-in-daemon", "old"),
                ("deleted-in-daemon", "old"),
                ("added-in-app", "app"),
            ]),
            mappings(&[
                ("edited-in-app", "old"),
                ("edited-in-daemon", "daemon"),
                ("deleted-in-app", "old"),
                ("added-in-daemon", "daemon"),
            ]),
            &mappings(&[
                ("edited-in-app", "old"),
                ("edited-in-daemon", "old"),
                ("deleted-in-daemon", "old"),
                ("deleted-in-app", "old"),
            ]),
        );
        assert_eq!(
            merged,
            Some(mappings(&[
                ("edited-in-app", "app"),
                ("edited-in-daemon", "daemon"),
                ("added-in-app", "app"),
                ("added-in-daemon", "daemon"),
            ]))
        );
    }

    #[test]
    fn merge_prefers_app_when_both_sides_changed() {
        let merged = merge(
            stored(&[("edited-in-both", "app"), ("deleted-in-daemon", "app")]),
            mappings(&[("edited-in-both", "daemon"), ("deleted-in-app", "daemon")]),
            &mappings(&[
                ("edited-in-both", "old"),
                ("deleted-in-daemon", "old"),
                ("deleted-in-app", "old"),
            ]),
        );
        assert_eq!(
            merged,
            Some(mappings(&[
                ("edited-in-both", "app"),
                ("deleted-in-daemon", "app")
            ]))
        );
    }

    /// 저장 파일을 다 읽지 못했으면, 없는 항목을 앱에서 지운 것으로 보면 안 된다.
    #[test]
    fn merge_keeps_daemon_items_when_stored_list_is_incomplete() {
        let both = mappings(&[("both", "old")]);
        assert_eq!(
            merge(Stored::default(), both.clone(), &both),
            Some(both.clone())
        );
    }

    /// 빈 목록도 보내야 반대쪽에서 지워진다. 양쪽 다 비어 있던 목록은 보내지 않는다.
    #[test]
    fn merge_sends_empty_list_when_everything_was_deleted() {
        let synced = rule_lists(&[("deleted", "old")]);

        for commands in [
            stored_lists(&[("deleted", "old")]).merge_commands(RuleLists::default(), &synced),
            stored_lists(&[]).merge_commands(synced.clone(), &synced),
        ] {
            assert!(matches!(
                commands.as_slice(),
                [ClientCommand::UpdateHostMappings { mappings }] if mappings.is_empty()
            ));
        }
    }

    #[test]
    fn synced_rules_apply_only_to_the_same_daemon() {
        let mut sync = list_sync_with_path(None);
        let first = connect(&mut sync, Some("a"), &[("one", "old")]);
        assert_eq!(first.synced, RuleLists::default());
        sync.1.confirm(&stored_lists(&[("one", "old")]));

        sync.0.filter(DaemonMessage::Reconnected);
        let same = connect(&mut sync, Some("a"), &[]);
        assert_eq!(same.synced, rule_lists(&[("one", "old")]));

        // 새로 뜬 데몬이 비어 있는 것은 외부에서 지운 것이 아니다.
        sync.0.filter(DaemonMessage::Reconnected);
        let restarted = connect(&mut sync, Some("b"), &[]);
        assert_eq!(restarted.synced, RuleLists::default());
    }

    #[test]
    fn synced_rules_are_ignored_when_daemon_has_no_id() {
        let mut sync = list_sync_with_path(None);
        connect(&mut sync, None, &[("one", "old")]);
        sync.1.confirm(&stored_lists(&[("one", "old")]));

        sync.0.filter(DaemonMessage::Reconnected);
        assert_eq!(connect(&mut sync, None, &[]).synced, RuleLists::default());
    }

    /// 화면이 변경 알림을 놓쳐 저장하지 못한 외부의 변경을 앱에서 바꾼 것으로 보면 안 된다.
    #[test]
    fn only_rules_stored_in_app_are_confirmed() {
        let mut sync = list_sync_with_path(None);
        connect(
            &mut sync,
            Some("a"),
            &[("one", "old"), ("missed", "daemon")],
        );

        assert!(!sync
            .1
            .confirm(&stored_lists(&[("one", "old"), ("not-in-daemon", "app")])));
        assert_eq!(
            lock(&sync.1.state).synced.lists,
            rule_lists(&[("one", "old")])
        );

        assert!(sync
            .1
            .confirm(&stored_lists(&[("one", "old"), ("missed", "daemon")])));
    }

    /// 한쪽에서 바꿨지만 아직 반대쪽에 반영되지 않았으면, 바꾸기 전 내용을 기억해야 한다.
    #[test]
    fn last_confirmed_content_remains_until_both_sides_match() {
        let mut sync = list_sync_with_path(None);
        connect(&mut sync, Some("a"), &[("one", "old"), ("two", "old")]);
        sync.1
            .confirm(&stored_lists(&[("one", "old"), ("two", "old")]));
        let synced =
            |sync: &(InitialListCollector, ListSync)| lock(&sync.1.state).synced.lists.clone();

        sync.1.confirm(&stored_lists(&[("one", "app")]));
        assert_eq!(synced(&sync), rule_lists(&[("one", "old"), ("two", "old")]));

        sync.0.filter(mappings_updated(&[("one", "app")]));
        assert_eq!(synced(&sync), rule_lists(&[("one", "old")]));

        assert!(sync.1.confirm(&stored_lists(&[("one", "app")])));
        assert_eq!(synced(&sync), rule_lists(&[("one", "app")]));
    }

    #[test]
    fn synced_rules_survive_app_restart() {
        let path = std::env::temp_dir().join(format!("synced_rules_{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);

        let mut sync = list_sync_with_path(Some(path.clone()));
        connect(&mut sync, Some("a"), &[("one", "old")]);
        sync.1.confirm(&stored_lists(&[("one", "old")]));

        let mut sync = list_sync_with_path(Some(path.clone()));
        let next = connect(&mut sync, Some("a"), &[]);
        let _ = std::fs::remove_file(&path);
        assert_eq!(next.synced, rule_lists(&[("one", "old")]));
    }

    #[test]
    fn parse_items_skips_only_unreadable_items() {
        let ok = json!({
            "id": "ok", "source_host": "a.test", "source_port": null,
            "target_host": "127.0.0.1", "target_port": null, "enabled": true
        });
        let parse = |state: Value| -> Stored<HostMapping> { parse_items(&state, "hostMappings") };

        let all = parse(json!({ "hostMappings": [ok] }));
        assert_eq!((all.items.len(), all.complete), (1, true));

        let some = parse(json!({ "hostMappings": [{ "id": "broken" }, ok] }));
        assert_eq!((some.items.len(), some.complete), (1, false));

        let missing = parse(Value::Null);
        assert_eq!((missing.items.len(), missing.complete), (0, false));
    }

    /// 프런트엔드 server-replay-store가 저장하는 형태 그대로 읽어야 한다.
    #[test]
    fn replay_entries_are_read_only_when_enabled() {
        let read = |enabled: bool| {
            let entries = enabled_replay_entries(&json!({
                "entries": [{
                    "id": "saved", "method": "GET", "url": "https://api.test/saved",
                    "status": 200, "headers": {}
                }],
                "enabled": enabled
            }));
            (entries.items.len(), entries.complete)
        };
        assert_eq!(read(true), (1, true));
        assert_eq!(read(false), (0, true));
        assert!(!enabled_replay_entries(&Value::Null).complete);
    }

    #[test]
    fn initial_lists_are_collected_instead_of_forwarded() {
        let (collector, mut list_sync) = list_sync_with_path(None);

        // 빈 목록이 화면에 전달되면 저장된 목록이 지워진다.
        assert!(collector
            .filter(DaemonMessage::InterceptRulesUpdated { rules: vec![] })
            .is_none());
        assert!(collector
            .filter(mappings_updated(&[("external", "daemon")]))
            .is_none());
        assert!(next_connection(&mut list_sync).is_none());

        assert!(collector.filter(script_status()).is_some());
        let sync = next_connection(&mut list_sync).unwrap();
        assert_eq!(sync.lists, rule_lists(&[("external", "daemon")]));
        assert!(!sync.is_reconnect);
    }

    #[test]
    fn updates_after_initial_sync_are_forwarded() {
        let (collector, mut list_sync) = list_sync_with_path(None);
        collector.filter(script_status());
        next_connection(&mut list_sync).unwrap();

        assert!(collector
            .filter(mappings_updated(&[("later", "daemon")]))
            .is_some());
        collector.filter(script_status());
        assert!(next_connection(&mut list_sync).is_none());
    }

    #[test]
    fn lists_are_collected_again_after_reconnect() {
        let (collector, mut list_sync) = list_sync_with_path(None);
        collector.filter(script_status());
        next_connection(&mut list_sync).unwrap();

        assert!(collector.filter(DaemonMessage::Reconnected).is_some());
        assert!(collector.filter(mappings_updated(&[])).is_none());
        assert!(collector.filter(ssl_list_updated()).is_none());
        collector.filter(script_status());

        let sync = next_connection(&mut list_sync).unwrap();
        assert!(sync.lists.host_mappings.is_empty());
        assert!(sync.is_reconnect);
        assert!(collector.filter(ssl_list_updated()).is_some());
    }
}
