use n0_future::time::{self, Duration};

use crate::client::socket::{Incoming, Socket};
use crate::wire::{Blob, Bytes, ClientFrame, ErrorCode, ServerFrame, KEYS_SINCE, MAX_DEVICES_PER_CLAIM};

const HELLO_WAIT: Duration = Duration::from_secs(10);
const ANSWER_WAIT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyDirectoryError {
    #[error("could not reach the sync server: {0}")]
    Unreachable(String),
    #[error("this sync server does not keep device keys yet")]
    TooOld,
    #[error("the sync server refused: {0:?}")]
    Refused(ErrorCode),
    #[error("the sync server did not answer")]
    Unanswered,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyAsk {
    pub account: [u8; 32],
    pub devices: Vec<[u8; 32]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyAnswer {
    pub account: [u8; 32],
    pub found: Option<Vec<u8>>,
}

pub fn publish_frame(upload: Vec<u8>) -> ClientFrame {
    ClientFrame::PublishKeys { upload: Blob(upload) }
}

pub fn claim_frame(ask: &KeyAsk) -> ClientFrame {
    ClientFrame::ClaimKeys {
        account: Bytes(ask.account),
        devices: ask.devices.iter().take(MAX_DEVICES_PER_CLAIM).copied().map(Bytes).collect(),
    }
}

pub async fn publish(url: &str, upload: Vec<u8>) -> Result<u32, KeyDirectoryError> {
    let mut socket = Socket::connect(url).await.map_err(KeyDirectoryError::Unreachable)?;
    let outcome = match greeted(&mut socket).await {
        Ok(()) => published(&mut socket, upload).await,
        Err(e) => Err(e),
    };
    socket.close().await;
    outcome
}

pub async fn claim(url: &str, asks: &[KeyAsk]) -> Result<Vec<KeyAnswer>, KeyDirectoryError> {
    let mut socket = Socket::connect(url).await.map_err(KeyDirectoryError::Unreachable)?;
    let outcome = match greeted(&mut socket).await {
        Ok(()) => claimed(&mut socket, asks).await,
        Err(e) => Err(e),
    };
    socket.close().await;
    outcome
}

async fn greeted(socket: &mut Socket) -> Result<(), KeyDirectoryError> {
    let greeting = match time::timeout(HELLO_WAIT, next_frame(socket)).await {
        Ok(Some(frame)) => frame.greeting().ok_or_else(|| KeyDirectoryError::Unreachable("no greeting".into()))?,
        _ => return Err(KeyDirectoryError::Unreachable("no greeting".into())),
    };
    if greeting.protocol < KEYS_SINCE {
        return Err(KeyDirectoryError::TooOld);
    }
    Ok(())
}

async fn published(socket: &mut Socket, upload: Vec<u8>) -> Result<u32, KeyDirectoryError> {
    send(socket, &publish_frame(upload)).await?;
    let answer = time::timeout(ANSWER_WAIT, async {
        loop {
            match next_frame(socket).await? {
                ServerFrame::KeysPublished { left, .. } => return Some(Ok(left)),
                ServerFrame::Error { code, stream: None, nonce: None, .. } => return Some(Err(KeyDirectoryError::Refused(code))),
                _ => {}
            }
        }
    })
    .await;
    answer.ok().flatten().unwrap_or(Err(KeyDirectoryError::Unanswered))
}

async fn claimed(socket: &mut Socket, asks: &[KeyAsk]) -> Result<Vec<KeyAnswer>, KeyDirectoryError> {
    let mut answers = Vec::with_capacity(asks.len());
    for ask in asks {
        send(socket, &claim_frame(ask)).await?;
        let answer = time::timeout(ANSWER_WAIT, async {
            loop {
                match next_frame(socket).await? {
                    ServerFrame::Keys { account, found } if account.0 == ask.account => {
                        return Some(Ok(KeyAnswer { account: account.0, found: found.map(|blob| blob.0) }))
                    }
                    ServerFrame::Error { code, stream: None, nonce: None, .. } => return Some(Err(KeyDirectoryError::Refused(code))),
                    _ => {}
                }
            }
        })
        .await;
        answers.push(answer.ok().flatten().unwrap_or(Err(KeyDirectoryError::Unanswered))?);
    }
    Ok(answers)
}

async fn send(socket: &mut Socket, frame: &ClientFrame) -> Result<(), KeyDirectoryError> {
    let text = serde_json::to_string(frame).map_err(|_| KeyDirectoryError::Refused(ErrorCode::BadFrame))?;
    socket.send(text).await.map_err(|_| KeyDirectoryError::Unanswered)
}

async fn next_frame(socket: &mut Socket) -> Option<ServerFrame> {
    loop {
        match socket.next().await {
            Incoming::Text(text) => {
                if let Ok(frame) = serde_json::from_str::<ServerFrame>(&text) {
                    return Some(frame);
                }
            }
            Incoming::Other => {}
            Incoming::Closed => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claim_asks_for_at_most_the_allowed_devices() {
        let ask = KeyAsk { account: [1; 32], devices: (0..40u8).map(|n| [n; 32]).collect() };
        let ClientFrame::ClaimKeys { account, devices } = claim_frame(&ask) else { panic!("a claim") };
        assert_eq!(account.0, [1; 32]);
        assert_eq!(devices.len(), MAX_DEVICES_PER_CLAIM);
        assert_eq!(devices[0].0, [0; 32]);
    }

    #[test]
    fn key_frames_travel_as_tagged_json() {
        let json = serde_json::to_value(publish_frame(vec![1, 2, 3])).unwrap();
        assert_eq!(json["t"], "publish_keys");
        let json = serde_json::to_value(claim_frame(&KeyAsk { account: [2; 32], devices: vec![[3; 32]] })).unwrap();
        assert_eq!(json["t"], "claim_keys");
        for frame in [
            ServerFrame::KeysPublished { device: Bytes([4; 32]), left: 12 },
            ServerFrame::Keys { account: Bytes([5; 32]), found: Some(Blob(vec![6, 7])) },
            ServerFrame::Keys { account: Bytes([5; 32]), found: None },
        ] {
            let text = serde_json::to_string(&frame).unwrap();
            assert_eq!(serde_json::from_str::<ServerFrame>(&text).unwrap(), frame);
        }
        let empty = serde_json::to_value(ServerFrame::Keys { account: Bytes([5; 32]), found: None }).unwrap();
        assert!(empty.get("found").is_none());
    }
}
