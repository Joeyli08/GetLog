use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::Response;
use serde_json::json;

use crate::AppState;

pub async fn ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn handle_socket(mut socket: WebSocket, state: AppState) {
    state.touch();
    let engine = state.engine.clone();
    let mut rx = state.events.subscribe();

    // 快照构建包含串口枚举与历史帧渲染，放到阻塞线程池避免卡住异步运行时
    let snap_engine = engine.clone();
    let snapshot = match tokio::task::spawn_blocking(move || {
        json!({
            "type": "snapshot",
            "ports": snap_engine.list_ports(),
            "status": snap_engine.status(),
            "config": snap_engine.config(),
            "log": snap_engine.log_status(),
            "recent_frames": snap_engine.frames(200, false),
        })
    })
    .await
    {
        Ok(snapshot) => snapshot,
        Err(_) => return,
    };
    if socket
        .send(Message::Text(snapshot.to_string().into()))
        .await
        .is_err()
    {
        return;
    }

    loop {
        tokio::select! {
            event = rx.recv() => {
                match event {
                    Ok(text) => {
                        if socket.send(Message::Text(text.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        let msg = json!({ "type": "lagged", "skipped": skipped });
                        if socket.send(Message::Text(msg.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = socket.recv() => {
                state.touch();
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        if text.trim() == "{\"type\":\"ping\"}" {
                            let _ = socket.send(Message::Text("{\"type\":\"pong\"}".into())).await;
                        }
                    }
                    Some(Ok(Message::Ping(data))) => {
                        let _ = socket.send(Message::Pong(data)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
        }
    }
}
