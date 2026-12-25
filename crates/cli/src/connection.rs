use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use cheolsu_ops::context::{OpsContext, OpsStore};
use proxy_daemon::{connect_to_daemon, is_daemon_running, DaemonMessage};
use tokio::sync::Mutex as TokioMutex;

/// 데몬의 초기 동기화를 기다리는 최대 시간
const INITIAL_SYNC_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

pub async fn connect() -> Result<OpsContext, String> {
    if is_daemon_running().is_none() {
        return Err("Cheolsu Proxy 데몬이 실행 중이 아닙니다. 먼저 프록시를 시작해주세요.".into());
    }

    let store = OpsStore::new();
    let store_clone = store.clone();
    let synced = Arc::new(AtomicBool::new(false));
    let synced_clone = synced.clone();

    let conn = connect_to_daemon(move |msg| {
        // 데몬은 ScriptStatus를 초기 동기화의 마지막 메시지로 보낸다.
        let is_last = matches!(msg, DaemonMessage::ScriptStatus { .. });
        store_clone.handle_daemon_message(msg);
        if is_last {
            synced_clone.store(true, Ordering::Release);
        }
    })
    .await
    .map_err(|e| format!("데몬 연결 실패: {}", e))?;

    // 규칙 추가/삭제는 목록 전체를 보내 갱신한다. 동기화가 끝나기 전에 진행하면 아직 받지 못한
    // 기존 항목을 덮어쓰므로, 끝까지 기다리고 끝나지 않으면 실패로 처리한다.
    let deadline = tokio::time::Instant::now() + INITIAL_SYNC_TIMEOUT;
    while !synced.load(Ordering::Acquire) {
        if tokio::time::Instant::now() >= deadline {
            return Err("데몬의 현재 상태를 받지 못했습니다. 잠시 후 다시 시도해주세요.".into());
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }

    Ok(OpsContext {
        store,
        daemon_conn: Arc::new(TokioMutex::new(Some(conn))),
    })
}
