#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use core_api::{ApiConfig, Router, params, serve};
use core_events::{BusEvent, EventBus};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

fn router() -> Arc<Router> {
    let mut r = Router::new();
    r.register("echo", |p: Value| async move {
        let v: Value = params(p)?;
        Ok(v)
    });
    Arc::new(r)
}

async fn next_json<S>(ws: &mut S) -> Value
where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    loop {
        match tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .unwrap()
        {
            Some(Ok(Message::Text(t))) => return serde_json::from_str(&t).unwrap(),
            Some(Ok(_)) => {}
            other => panic!("connection ended: {other:?}"),
        }
    }
}

#[tokio::test]
async fn header_auth_calls_and_event_subscription() {
    let bus = EventBus::new(64);
    let server = serve(router(), bus.clone(), ApiConfig::default())
        .await
        .unwrap();
    assert!(server.addr().ip().is_loopback());

    let mut req = server.url().into_client_request().unwrap();
    req.headers_mut().insert(
        "authorization",
        format!("Bearer {}", server.token().expose())
            .parse()
            .unwrap(),
    );
    let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();

    ws.send(Message::text(
        json!({"jsonrpc":"2.0","id":1,"method":"echo","params":{"a":1}}).to_string(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["result"], json!({"a": 1}));

    ws.send(Message::text(json!({"jsonrpc":"2.0","id":2,"method":"events.subscribe","params":{"prefixes":["process."]}}).to_string()))
        .await
        .unwrap();
    assert_eq!(next_json(&mut ws).await["id"], json!(2));
    bus.publish(BusEvent {
        topic: "other.x".into(),
        payload: json!(0),
        seq: None,
    });
    bus.publish(BusEvent {
        topic: "process.state_changed".into(),
        payload: json!({"id": "p"}),
        seq: Some(4),
    });
    let note = next_json(&mut ws).await;
    assert_eq!(note["method"], "event");
    assert_eq!(note["params"]["topic"], "process.state_changed");
    server.stop().await;
}

#[tokio::test]
async fn first_message_auth_for_browsers_and_rejections() {
    let config = ApiConfig {
        allowed_origins: vec!["http://localhost:1420".into()],
        auth_timeout: Duration::from_millis(300),
        ..ApiConfig::default()
    };
    let server = serve(router(), EventBus::new(16), config).await.unwrap();

    // Browser-style: allowed origin, token in first message.
    let mut req = server.url().into_client_request().unwrap();
    req.headers_mut()
        .insert("origin", "http://localhost:1420".parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    ws.send(Message::text(
        json!({"jsonrpc":"2.0","id":1,"method":"session.authenticate","params":{"token": server.token().expose()}}).to_string(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["result"]["authenticated"], true);
    ws.send(Message::text(
        json!({"jsonrpc":"2.0","id":2,"method":"echo","params":[1]}).to_string(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["result"], json!([1]));

    // Unknown origin is refused at the handshake.
    let mut req = server.url().into_client_request().unwrap();
    req.headers_mut()
        .insert("origin", "https://evil.example".parse().unwrap());
    assert!(tokio_tungstenite::connect_async(req).await.is_err());

    // Wrong bearer token is refused at the handshake.
    let mut req = server.url().into_client_request().unwrap();
    req.headers_mut()
        .insert("authorization", "Bearer nope".parse().unwrap());
    assert!(tokio_tungstenite::connect_async(req).await.is_err());

    // Calling before authenticating is refused and the socket closed.
    let (mut ws, _) = tokio_tungstenite::connect_async(server.url())
        .await
        .unwrap();
    ws.send(Message::text(
        json!({"jsonrpc":"2.0","id":1,"method":"echo","params":[1]}).to_string(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["error"]["code"], json!(-32001));

    // Silent connections time out.
    let (mut ws, _) = tokio_tungstenite::connect_async(server.url())
        .await
        .unwrap();
    assert_eq!(next_json(&mut ws).await["error"]["code"], json!(-32001));
    server.stop().await;
}
