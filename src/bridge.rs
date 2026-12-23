// SPDX-License-Identifier: GPL-2.0-only
//! Minimal JSON-Lines bridge compatible with the NPP-User v3 host protocol.
//!
//! The SDK's dispatcher strips ancsGranted from config before calling plugin
//! hooks, so this plugin owns a small protocol layer that keeps that explicit
//! grant bit. RPC calls are correlated by sequence number while a separate
//! reader thread resolves replies.

use serde_json::{Map, Value};
use std::collections::HashMap;
use std::io::{self, Write};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RpcError {
    Failed(String),
    Timeout,
    Io(String),
    Disconnected,
}

impl RpcError {
    pub fn is_permission_error(&self) -> bool {
        matches!(self, Self::Failed(message) if message.to_ascii_lowercase().contains("permission"))
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Failed(_) => "failed",
            Self::Timeout => "timeout",
            Self::Io(_) => "io",
            Self::Disconnected => "disconnected",
        }
    }
}

#[derive(Clone)]
pub struct HostClient {
    stdout: Arc<Mutex<Box<dyn Write + Send>>>,
    stderr: Arc<Mutex<Box<dyn Write + Send>>>,
    next_seq: Arc<AtomicI64>,
    pending: Arc<Mutex<HashMap<i64, mpsc::Sender<Value>>>>,
}

impl HostClient {
    pub fn new<O, E>(stdout: O, stderr: E) -> Self
    where
        O: Write + Send + 'static,
        E: Write + Send + 'static,
    {
        Self {
            stdout: Arc::new(Mutex::new(Box::new(stdout))),
            stderr: Arc::new(Mutex::new(Box::new(stderr))),
            next_seq: Arc::new(AtomicI64::new(0)),
            pending: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn stdio() -> Self {
        Self::new(io::stdout(), io::stderr())
    }

    pub fn send_json(&self, value: &Value) -> io::Result<()> {
        let mut line = serde_json::to_string(value)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        line.push('\n');
        let mut stdout = self.stdout.lock().unwrap_or_else(|e| e.into_inner());
        stdout.write_all(line.as_bytes())?;
        stdout.flush()
    }

    pub fn log(&self, message: &str) {
        let mut stderr = self.stderr.lock().unwrap_or_else(|e| e.into_inner());
        let _ = stderr.write_all(message.as_bytes());
        let _ = stderr.write_all(b"\n");
        let _ = stderr.flush();
    }

    pub fn resolve_reply(&self, reply: &Value) {
        let Some(seq) = reply.get("seq").and_then(Value::as_i64) else {
            return;
        };
        let sender = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&seq);
        if let Some(sender) = sender {
            let _ = sender.send(reply.clone());
        }
    }

    /// Sends one host call and waits for the matching reply.
    ///
    /// Never call this from the stdin reader thread: replies are resolved only
    /// by that thread. The engine thread may block here without stalling input.
    pub fn call(
        &self,
        name: &str,
        mut args: Map<String, Value>,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        let seq = self.next_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let (sender, receiver) = mpsc::channel();
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(seq, sender);

        args.insert("call".to_string(), Value::String(name.to_string()));
        args.insert("seq".to_string(), Value::from(seq));
        if let Err(error) = self.send_json(&Value::Object(args)) {
            self.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&seq);
            return Err(RpcError::Io(error.to_string()));
        }

        match receiver.recv_timeout(timeout) {
            Ok(reply) => {
                if reply.get("ok").and_then(Value::as_bool) == Some(true) {
                    Ok(reply)
                } else {
                    let message = reply
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("rpc failed")
                        .to_string();
                    Err(RpcError::Failed(message))
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&seq);
                Err(RpcError::Timeout)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&seq);
                Err(RpcError::Disconnected)
            }
        }
    }

    pub fn call_value(
        &self,
        name: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        let map = match args {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        self.call(name, map, timeout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex as StdMutex;

    #[derive(Clone)]
    struct Buffer(Arc<StdMutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn sends_a_numbered_call_and_resolves_ok_reply() {
        let out = Buffer(Arc::new(StdMutex::new(Vec::new())));
        let err = Buffer(Arc::new(StdMutex::new(Vec::new())));
        let client = HostClient::new(out.clone(), err);
        let waiting = client.clone();
        let handle = std::thread::spawn(move || {
            let mut args = Map::new();
            args.insert("text".into(), json!("hello"));
            waiting.call("clipboard", args, Duration::from_secs(2))
        });
        for _ in 0..100 {
            let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
            if let Some(line) = text.lines().next() {
                let value: Value = serde_json::from_str(line).unwrap();
                assert_eq!(value["call"], "clipboard");
                assert_eq!(value["text"], "hello");
                let seq = value["seq"].as_i64().unwrap();
                client.resolve_reply(&json!({"do": "reply", "seq": seq, "ok": true}));
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let reply = handle.join().unwrap().unwrap();
        assert_eq!(reply["ok"], true);
    }

    #[test]
    fn failure_reply_becomes_permission_error() {
        let output = Arc::new(StdMutex::new(Vec::new()));
        let out = Buffer(output.clone());
        let client = HostClient::new(out, Buffer(Arc::new(StdMutex::new(Vec::new()))));
        let waiting = client.clone();
        let handle =
            std::thread::spawn(move || waiting.call("set_bar", Map::new(), Duration::from_secs(2)));
        let mut replied = false;
        for _ in 0..200 {
            let text = String::from_utf8(output.lock().unwrap().clone()).unwrap();
            if let Some(line) = text.lines().next() {
                let value: Value = serde_json::from_str(line).unwrap();
                let seq = value["seq"].as_i64().unwrap();
                client.resolve_reply(
                    &json!({"do":"reply","seq":seq,"ok":false,"error":"permission: ui-bar"}),
                );
                replied = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(replied);
        let error = handle.join().unwrap().unwrap_err();
        assert!(error.is_permission_error());
        assert_eq!(error.kind(), "failed");
    }
}
