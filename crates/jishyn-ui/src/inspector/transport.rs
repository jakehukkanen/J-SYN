//! Non-blocking Unix domain socket client for the Tier 1 UI Inspector protocol.

#[cfg(unix)]
mod unix_client {
    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
    use std::time::Duration;

    use pluginchamber_inspector_protocol::{
        HostMessage, INSPECTOR_SOCK_ENV, PROTOCOL_VERSION, PluginMessage, UiTreeSnapshot,
        decode_ndjson, encode_ndjson,
    };

    const MAX_LINE_BYTES: usize = 1024 * 1024;

    /// Non-blocking pull-on-demand Unix domain socket client for the Tier 1 UI Inspector.
    pub struct InspectorClient {
        plugin_id: String,
        parent_window_id: Arc<AtomicU32>,
        stream: Option<UnixStream>,
        buf: Vec<u8>,
        connect_attempted: bool,
        pending_requests: Vec<u64>,
        req_tick: AtomicU64,
    }

    impl InspectorClient {
        pub fn new(plugin_id: impl Into<String>, parent_window_id: Arc<AtomicU32>) -> Self {
            Self {
                plugin_id: plugin_id.into(),
                parent_window_id,
                stream: None,
                buf: Vec::with_capacity(512),
                connect_attempted: false,
                pending_requests: Vec::new(),
                req_tick: AtomicU64::new(0),
            }
        }

        #[inline]
        pub fn parent_window_id(&self) -> u32 {
            self.parent_window_id.load(Ordering::Acquire)
        }

        fn attach_stream(&mut self, mut stream: UnixStream, win_id: u32) -> bool {
            let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
            let Ok(hello) = encode_ndjson(&PluginMessage::Hello {
                protocol_version: PROTOCOL_VERSION,
                parent_window_id: win_id,
                plugin_id: self.plugin_id.clone(),
            }) else {
                return false;
            };
            if stream.write_all(hello.as_bytes()).is_err() || stream.flush().is_err() {
                return false;
            }
            if stream.set_nonblocking(true).is_err() {
                return false;
            }
            self.stream = Some(stream);
            true
        }

        fn ensure_connected(&mut self) {
            if self.stream.is_some() || self.connect_attempted {
                return;
            }
            let Ok(sock_path) = std::env::var(INSPECTOR_SOCK_ENV) else {
                self.connect_attempted = true;
                return;
            };
            if sock_path.trim().is_empty() {
                self.connect_attempted = true;
                return;
            }
            let win_id = self.parent_window_id.load(Ordering::Acquire);
            if win_id == 0 {
                // Wait until `InspectorEditorWrapper::spawn` records the X11 parent window ID.
                return;
            }
            self.connect_attempted = true;

            let Ok(stream) = UnixStream::connect(&sock_path) else {
                return;
            };
            let _ = self.attach_stream(stream, win_id);
        }

        #[cfg(test)]
        pub(super) fn attach_test_stream(&mut self, stream: UnixStream) -> bool {
            self.connect_attempted = true;
            let win_id = self.parent_window_id.load(Ordering::Acquire);
            self.attach_stream(stream, win_id)
        }

        /// Polls the socket without blocking; increments and returns the request tick only when
        /// one or more `DumpTree` requests arrive.
        pub fn poll_requests(&mut self) -> u64 {
            self.ensure_connected();
            let Some(stream) = self.stream.as_mut() else {
                return self.req_tick.load(Ordering::Relaxed);
            };

            let mut tmp = [0u8; 1024];
            let mut disconnected = false;
            loop {
                match stream.read(&mut tmp) {
                    Ok(0) => {
                        disconnected = true;
                        break;
                    }
                    Ok(n) => {
                        if self.buf.len().saturating_add(n) > MAX_LINE_BYTES {
                            self.buf.clear();
                            disconnected = true;
                            break;
                        }
                        self.buf.extend_from_slice(&tmp[..n]);
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected {
                self.stream = None;
            }

            let mut received = 0usize;
            while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = self.buf.drain(..=pos).collect();
                if let Ok(line) = String::from_utf8(line_bytes) {
                    if let Ok(HostMessage::DumpTree { request_id }) = decode_ndjson(&line) {
                        self.pending_requests.push(request_id);
                        received += 1;
                    }
                }
            }

            if received > 0 {
                self.req_tick.fetch_add(1, Ordering::Relaxed) + 1
            } else {
                self.req_tick.load(Ordering::Relaxed)
            }
        }

        pub fn take_pending_requests(&mut self) -> Vec<u64> {
            std::mem::take(&mut self.pending_requests)
        }

        pub fn send_snapshot(&mut self, request_id: u64, snapshot: UiTreeSnapshot) {
            let Some(stream) = self.stream.as_mut() else {
                return;
            };
            let Ok(line) = encode_ndjson(&PluginMessage::TreeSnapshot {
                request_id,
                snapshot,
            }) else {
                return;
            };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            let ok = stream.write_all(line.as_bytes()).is_ok() && stream.flush().is_ok();
            let _ = stream.set_nonblocking(true);
            if !ok {
                self.stream = None;
            }
        }

        pub fn send_error(&mut self, request_id: u64, message: String) {
            let Some(stream) = self.stream.as_mut() else {
                return;
            };
            let Ok(line) = encode_ndjson(&PluginMessage::Error {
                request_id,
                message,
            }) else {
                return;
            };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
            let ok = stream.write_all(line.as_bytes()).is_ok() && stream.flush().is_ok();
            let _ = stream.set_nonblocking(true);
            if !ok {
                self.stream = None;
            }
        }
    }
}

#[cfg(not(unix))]
mod unix_client {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use pluginchamber_inspector_protocol::UiTreeSnapshot;

    pub struct InspectorClient {
        parent_window_id: Arc<AtomicU32>,
    }

    impl InspectorClient {
        pub fn new(_plugin_id: impl Into<String>, parent_window_id: Arc<AtomicU32>) -> Self {
            Self { parent_window_id }
        }

        pub fn parent_window_id(&self) -> u32 {
            self.parent_window_id.load(Ordering::Acquire)
        }

        pub fn poll_requests(&mut self) -> u64 {
            0
        }

        pub fn take_pending_requests(&mut self) -> Vec<u64> {
            Vec::new()
        }

        pub fn send_snapshot(&mut self, _request_id: u64, _snapshot: UiTreeSnapshot) {}

        pub fn send_error(&mut self, _request_id: u64, _message: String) {}
    }
}

pub use unix_client::InspectorClient;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU32;
    use std::time::{Duration, Instant};

    use pluginchamber_inspector_protocol::{
        HostMessage, PROTOCOL_VERSION, PluginMessage, UiTreeSnapshot, decode_ndjson, encode_ndjson,
    };

    #[test]
    fn inspector_client_ndjson_hello_and_dump_tree_roundtrip() {
        let (client_stream, mut server_stream) = UnixStream::pair().expect("create unix pair");
        server_stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();

        let win_id = Arc::new(AtomicU32::new(0x00A0_0042));
        let mut client = InspectorClient::new("com.jakehukkanen.jishyn", win_id);
        assert!(client.attach_test_stream(client_stream));
        assert_eq!(client.poll_requests(), 0);

        let mut reader = BufReader::new(server_stream.try_clone().unwrap());
        let mut hello_line = String::new();
        reader.read_line(&mut hello_line).unwrap();
        let hello: PluginMessage = decode_ndjson(&hello_line).unwrap();
        assert_eq!(
            hello,
            PluginMessage::Hello {
                protocol_version: PROTOCOL_VERSION,
                parent_window_id: 0x00A0_0042,
                plugin_id: "com.jakehukkanen.jishyn".into(),
            }
        );

        let req_line = encode_ndjson(&HostMessage::DumpTree { request_id: 99 }).unwrap();
        server_stream.write_all(req_line.as_bytes()).unwrap();
        server_stream.flush().unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut tick = 0;
        while tick == 0 && Instant::now() < deadline {
            tick = client.poll_requests();
            if tick == 0 {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(tick, 1);
        assert_eq!(client.take_pending_requests(), vec![99]);

        let snap = UiTreeSnapshot {
            protocol_version: PROTOCOL_VERSION,
            plugin_id: "com.jakehukkanen.jishyn".into(),
            parent_window_id: 0x00A0_0042,
            scale_factor: 1.0,
            window_size_physical: [1568, 882],
            window_size_logical: [1568.0, 882.0],
            nodes: Vec::new(),
        };
        client.send_snapshot(99, snap.clone());

        let mut resp_line = String::new();
        reader.read_line(&mut resp_line).unwrap();
        let resp: PluginMessage = decode_ndjson(&resp_line).unwrap();
        assert_eq!(
            resp,
            PluginMessage::TreeSnapshot {
                request_id: 99,
                snapshot: snap,
            }
        );
    }
}
