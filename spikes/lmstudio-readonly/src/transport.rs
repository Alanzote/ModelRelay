//! Bounded synchronous developer probe; only the fixed loopback LLM namespace.
use crate::{Error, MAX_MESSAGE_BYTES, SESSION_TIMEOUT, Session};
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    time::Instant,
};
use tungstenite::{Message, WebSocket, protocol::WebSocketConfig};

pub const ENDPOINT: &str = "ws://127.0.0.1:1234/llm";
struct DeadlineStream {
    tcp: TcpStream,
    deadline: Instant,
    handshake_remaining: Option<usize>,
}
impl DeadlineStream {
    fn remaining(&self) -> io::Result<std::time::Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))
    }
}
impl Read for DeadlineStream {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.tcp.set_read_timeout(Some(self.remaining()?))?;
        let limit = self
            .handshake_remaining
            .unwrap_or(bytes.len())
            .min(bytes.len());
        if limit == 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        let count = self.tcp.read(&mut bytes[..limit])?;
        if let Some(remaining) = &mut self.handshake_remaining {
            *remaining -= count;
        }
        Ok(count)
    }
}
impl Write for DeadlineStream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.tcp.set_write_timeout(Some(self.remaining()?))?;
        self.tcp.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.remaining()?;
        self.tcp.flush()
    }
}
pub(crate) struct Client {
    ws: WebSocket<DeadlineStream>,
    pub(crate) session: Session,
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.ws.get_mut().tcp.shutdown(Shutdown::Both);
    }
}
impl Client {
    pub(crate) fn connect(
        address: SocketAddr,
        url: &str,
        timeout: std::time::Duration,
    ) -> Result<Self, Error> {
        if !address.ip().is_loopback() {
            return Err(Error::Unexpected);
        }
        let now = Instant::now();
        let deadline = now + timeout;
        let tcp = TcpStream::connect_timeout(&address, timeout).map_err(|_| Error::Closed)?;
        let stream = DeadlineStream {
            tcp,
            deadline,
            handshake_remaining: Some(16 * 1024),
        };
        let config = WebSocketConfig::default()
            .read_buffer_size(8192)
            .write_buffer_size(0)
            .max_write_buffer_size(MAX_MESSAGE_BYTES + 1024)
            .max_frame_size(Some(MAX_MESSAGE_BYTES))
            .max_message_size(Some(MAX_MESSAGE_BYTES));
        // client_with_config performs one handshake only; it never follows HTTP redirects.
        let (mut ws, _) = tungstenite::client::client_with_config(url, stream, Some(config))
            .map_err(|_| Error::Closed)?;
        ws.get_mut().handshake_remaining = None;
        let mut client = Self {
            ws,
            session: Session::with_timeout(now, timeout),
        };
        let identifier: [u8; 24] = rand::random();
        let passkey: [u8; 24] = rand::random();
        fn hex(bytes: &[u8]) -> String {
            bytes.iter().map(|v| format!("{v:02x}")).collect()
        }
        client.send(json!({"authVersion":1,"clientIdentifier":format!("guest:{}",hex(&identifier)),"clientPasskey":hex(&passkey)}))?;
        if client.receive()?.is_some() {
            return Err(Error::Unexpected);
        }
        Ok(client)
    }
    pub(crate) fn send(&mut self, value: Value) -> Result<(), Error> {
        self.ws
            .send(Message::Text(value.to_string().into()))
            .map_err(|_| Error::Closed)
    }
    pub(crate) fn deadline(&mut self, deadline: Instant) {
        self.ws.get_mut().deadline = deadline;
    }
    pub(crate) fn raw(&mut self) -> Result<Value, Error> {
        let Message::Text(text) = self.ws.read().map_err(|_| Error::Closed)? else {
            return Err(Error::Unexpected);
        };
        let crate::UniqueValue(value) =
            serde_json::from_slice(text.as_bytes()).map_err(|_| Error::Malformed)?;
        Ok(value)
    }
    fn receive(&mut self) -> Result<Option<Value>, Error> {
        let message = self.ws.read().map_err(|_| Error::Closed)?;
        let Message::Text(text) = message else {
            return Err(Error::Unexpected);
        };
        self.session.receive(text.as_bytes(), Instant::now())
    }
    fn residents(&mut self) -> Result<Value, Error> {
        let request = self.session.list_loaded(Instant::now())?;
        self.send(request)?;
        self.receive()?.ok_or(Error::Unexpected)
    }
    fn config(&mut self, reference: &str, prediction: bool) -> Result<Value, Error> {
        let request = if prediction {
            self.session.prediction_config(reference, Instant::now())?
        } else {
            self.session.load_config(reference, Instant::now())?
        };
        self.send(request)?;
        self.receive()?.ok_or(Error::Unexpected)
    }
}
/// No arguments, environment credentials, discovery, redirects, retries or mutations.
pub fn probe() -> Result<Value, Error> {
    probe_at(
        "127.0.0.1:1234".parse().expect("constant address"),
        ENDPOINT,
        SESSION_TIMEOUT,
    )
}
fn probe_at(address: SocketAddr, url: &str, timeout: std::time::Duration) -> Result<Value, Error> {
    let mut client = Client::connect(address, url, timeout)?;
    let before = client.residents()?;
    let infos = before.as_array().ok_or(Error::InvalidResult)?;
    if infos.len() > 8 {
        return Err(Error::TooLarge);
    }
    let mut residents = Vec::new();
    for info in infos {
        let reference = info["instanceReference"]
            .as_str()
            .ok_or(Error::InvalidResult)?;
        let load = client.config(reference, false)?;
        let prediction = client.config(reference, true)?;
        residents.push(json!({"info":info,"loadKV":load,"basePredictionKV":prediction}));
    }
    let after = client.residents()?;
    Ok(json!({"residents":residents,"afterInfo":after}))
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread, time::Duration};
    fn run_mock<F>(timeout: Duration, server: F) -> Result<Value, Error>
    where
        F: FnOnce(TcpStream) + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            server(socket);
        });
        let result = probe_at(addr, &format!("ws://{addr}/llm"), timeout);
        handle.join().unwrap();
        result
    }
    fn auth(socket: TcpStream) -> WebSocket<TcpStream> {
        socket
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let mut ws = tungstenite::accept(socket).unwrap();
        let Message::Text(text) = ws.read().unwrap() else {
            panic!("expected auth");
        };
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["authVersion"], 1);
        assert!(
            value["clientIdentifier"]
                .as_str()
                .unwrap()
                .starts_with("guest:")
        );
        ws.send(Message::text(r#"{"success":true}"#)).unwrap();
        ws
    }
    #[test]
    fn live_mock_success_retains_unknown_fields() {
        let result = run_mock(Duration::from_secs(2), |socket| {
            let mut ws = auth(socket);
            for id in 0..4 {
                let Message::Text(text) = ws.read().unwrap() else { panic!() };
                let value: Value = serde_json::from_str(&text).unwrap();
                assert_eq!(value["callId"], id);
                let result = if id == 0 || id == 3 {
                    json!([{"type":"llm","identifier":"mock","modelKey":"mock-key","instanceReference":"mock-ref"}])
                } else {
                    assert_eq!(value["parameter"]["specifier"]["instanceReference"], "mock-ref");
                    json!({"fields":[{"key":"unknown.hardware","value":{"checked":true,"value":[1,false,null]}}]})
                };
                ws.send(Message::text(json!({"type":"rpcResult","callId":id,"result":result}).to_string())).unwrap();
            }
        }).unwrap();
        assert_eq!(
            result["residents"][0]["loadKV"]["fields"][0]["value"],
            json!({"checked":true,"value":[1,false,null]})
        );
    }
    #[test]
    fn malformed_remote_correlation_disconnect_binary_fail_closed() {
        for response in [
            Some("{"),
            Some(r#"{"type":"rpcError","callId":0,"error":{"secret":"never emitted"}}"#),
            Some(r#"{"type":"rpcResult","callId":1,"result":[]}"#),
            None,
        ] {
            assert!(
                run_mock(Duration::from_secs(2), move |socket| {
                    let mut ws = auth(socket);
                    ws.read().unwrap();
                    if let Some(response) = response {
                        ws.send(Message::text(response)).unwrap();
                    }
                })
                .is_err()
            );
        }
        assert!(
            run_mock(Duration::from_secs(2), |socket| {
                let mut ws = auth(socket);
                ws.read().unwrap();
                ws.send(Message::Binary(vec![1].into())).unwrap();
            })
            .is_err()
        );
    }
    #[test]
    fn oversized_frame_and_fragmented_message_fail_closed() {
        use tungstenite::protocol::frame::{
            Frame,
            coding::{Data, OpCode},
        };
        for fragmented in [false, true] {
            assert!(
                run_mock(Duration::from_secs(2), move |socket| {
                    let mut ws = auth(socket);
                    ws.read().unwrap();
                    if fragmented {
                        for index in 0..3 {
                            let opcode = if index == 0 {
                                Data::Text
                            } else {
                                Data::Continue
                            };
                            if ws
                                .send(Message::Frame(Frame::message(
                                    vec![b'a'; MAX_MESSAGE_BYTES / 2],
                                    OpCode::Data(opcode),
                                    index == 2,
                                )))
                                .is_err()
                            {
                                break;
                            }
                        }
                    } else {
                        let _ = ws.send(Message::text("a".repeat(MAX_MESSAGE_BYTES + 1)));
                    }
                })
                .is_err()
            );
        }
    }
    #[test]
    fn handshake_auth_and_rpc_share_absolute_deadline() {
        for stage in 0..3 {
            let start = Instant::now();
            assert!(
                run_mock(Duration::from_millis(80), move |socket| {
                    if stage == 0 {
                        thread::sleep(Duration::from_millis(150));
                        return;
                    }
                    let mut ws = tungstenite::accept(socket).unwrap();
                    ws.read().unwrap();
                    if stage == 1 {
                        thread::sleep(Duration::from_millis(150));
                        return;
                    }
                    thread::sleep(Duration::from_millis(50));
                    ws.send(Message::text(r#"{"success":true}"#)).unwrap();
                    ws.read().unwrap();
                    thread::sleep(Duration::from_millis(100));
                })
                .is_err()
            );
            assert!(start.elapsed() < Duration::from_millis(500));
        }
    }
    #[test]
    fn redirect_is_not_followed() {
        assert!(run_mock(Duration::from_secs(1), |mut socket| {
            let mut buffer = [0; 4096]; assert!(socket.read(&mut buffer).unwrap() > 0);
            socket.write_all(b"HTTP/1.1 302 Found\r\nLocation: ws://192.0.2.1:1234/llm\r\nContent-Length: 0\r\n\r\n").unwrap();
        }).is_err());
        assert!(
            Client::connect(
                "192.0.2.1:1234".parse().unwrap(),
                ENDPOINT,
                Duration::from_millis(1)
            )
            .is_err()
        );
    }
    #[test]
    fn handshake_budget_slow_drip_and_denied_auth_fail_closed() {
        assert!(
            run_mock(Duration::from_secs(1), |mut socket| {
                let mut request = [0; 4096];
                assert!(socket.read(&mut request).unwrap() > 0);
                let _ = socket.write_all(
                    format!(
                        "HTTP/1.1 101 Switching Protocols\r\nX-Oversized: {}",
                        "a".repeat(32 * 1024)
                    )
                    .as_bytes(),
                );
            })
            .is_err()
        );
        assert!(
            run_mock(Duration::from_millis(80), |mut socket| {
                for byte in b"HTTP/1.1 101 Switching Protocols\r\n" {
                    if socket.write_all(&[*byte]).is_err() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
            })
            .is_err()
        );
        assert!(
            run_mock(Duration::from_secs(1), |socket| {
                let mut ws = tungstenite::accept(socket).unwrap();
                ws.read().unwrap();
                ws.send(Message::text(r#"{"success":false,"error":"suppressed"}"#))
                    .unwrap();
            })
            .is_err()
        );
    }
    #[test]
    fn expired_stream_refuses_reads_and_writes_before_io() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let tcp = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (_peer, _) = listener.accept().unwrap();
        let mut stream = DeadlineStream {
            tcp,
            deadline: Instant::now(),
            handshake_remaining: None,
        };
        assert_eq!(
            stream.write(b"secret").unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        assert_eq!(
            stream.read(&mut [0; 1]).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        assert_eq!(stream.flush().unwrap_err().kind(), io::ErrorKind::TimedOut);
    }
}

#[cfg(test)]
#[path = "mock_lifecycle.rs"]
mod mock_lifecycle;
