//! Single explicit home Vosk transport. No discovery, DNS, proxy, redirects,
//! alternate provider, credentials, or transcript persistence.
use futures_util::{SinkExt, StreamExt};
use std::net::SocketAddrV4;
use tokio::net::TcpStream;
use tokio_tungstenite::{WebSocketStream, client_async_with_config, tungstenite::{Message, protocol::WebSocketConfig}};

/// Existing jarvis-vosk service speaks plain WebSocket on port 2700. Restrict
/// the pilot to a literal private or loopback IPv4 destination with this port.
pub(crate) fn endpoint(value: &str) -> Option<SocketAddrV4> {
    let endpoint: SocketAddrV4 = value.parse().ok()?;
    ((endpoint.ip().is_private() || endpoint.ip().is_loopback()) && endpoint.port() == 2700)
        .then_some(endpoint)
}

async fn socket(address: SocketAddrV4) -> Option<WebSocketStream<TcpStream>> {
    let tcp = TcpStream::connect(address).await.ok()?;
    let conf = WebSocketConfig::default()
        .max_message_size(Some(64 * 1024))
        .max_frame_size(Some(64 * 1024));
    let (ws, _) = client_async_with_config(format!("ws://{address}/"), tcp, Some(conf)).await.ok()?;
    Some(ws)
}

pub(crate) async fn probe(address: SocketAddrV4) -> bool {
    // Handshake-only, no PCM or personal metadata.
    let Some(mut ws) = socket(address).await else { return false };
    let _ = ws.close(None).await;
    true
}

pub(crate) async fn recognize(address: SocketAddrV4, pcm: &[i16]) -> Option<String> {
    if pcm.is_empty() || pcm.len() > 160_000 {
        return None;
    }
    let mut ws = socket(address).await?;
    ws.send(Message::Text(r#"{"config":{"sample_rate":16000}}"#.into())).await.ok()?;
    let binary: Vec<u8> = pcm.iter().flat_map(|sample| sample.to_le_bytes()).collect();
    ws.send(Message::Binary(binary.into())).await.ok()?;
    // The existing server sends a partial or complete result for every binary
    // request, then the final tail after EOF. Keep completed pieces only.
    let head = receive_transcript(&mut ws).await?;
    ws.send(Message::Text(r#"{"eof":1}"#.into())).await.ok()?;
    let tail = receive_transcript(&mut ws).await?;
    let _ = ws.close(None).await;
    let text = format!("{head} {tail}").trim().chars().take(2_000).collect::<String>();
    (!text.is_empty()).then_some(text)
}

async fn receive_transcript(ws: &mut WebSocketStream<TcpStream>) -> Option<String> {
    // Bounded control frames, one JSON message for each protocol step.
    for _ in 0..8 {
        match ws.next().await?.ok()? {
            Message::Text(payload) => {
                let v: serde_json::Value = serde_json::from_str(&payload).ok()?;
                if let Some(text) = v["text"].as_str() {
                    return Some(text.trim().chars().take(2_000).collect());
                }
                v["partial"].as_str()?;
                return Some(String::new());
            }
            Message::Ping(_) | Message::Pong(_) => {}
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_literal_explicit_local_vosk_endpoint_is_eligible() {
        for valid in ["127.0.0.1:2700", "192.168.10.90:2700", "172.16.0.1:2700", "10.0.0.1:2700"] {
            assert!(endpoint(valid).is_some());
        }
        for invalid in ["example.org:2700", "1.1.1.1:2700", "10.0.0.1:80", "10.0.0.1:2700/a",
                        "ws://10.0.0.1:2700", "169.254.169.254:2700", "[::1]:2700", "0.0.0.0:2700"] {
            assert!(endpoint(invalid).is_none());
        }
    }

    #[tokio::test]
    async fn actual_vosk_wire_uses_one_server_and_ignores_partial_results() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let std::net::SocketAddr::V4(address) = listener.local_addr().unwrap() else { unreachable!() };
        let mock = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            assert!(matches!(ws.next().await.unwrap().unwrap(), Message::Text(v) if v.contains("16000") && !v.contains("phrase_list")));
            assert!(matches!(ws.next().await.unwrap().unwrap(), Message::Binary(v) if v.as_ref() == [1, 0, 254, 255]));
            ws.send(Message::Text(r#"{"partial":"do not use"}"#.into())).await.unwrap();
            assert!(matches!(ws.next().await.unwrap().unwrap(), Message::Text(v) if v.contains("eof")));
            ws.send(Message::Text(r#"{"text":"синтетическая фраза"}"#.into())).await.unwrap();
        });
        let result = tokio::time::timeout(std::time::Duration::from_secs(2), recognize(address, &[1, -2]))
            .await.unwrap().unwrap();
        assert_eq!(result, "синтетическая фраза");
        mock.await.unwrap();
    }
}
