//! Requests written by hand, byte by byte, to a running `ferroreport serve`: what an HTTP client
//! would not send.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Server(Child, u16);

impl Server {
    fn start() -> Server {
        // A free port: the one this listener had.
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let child = Command::new(env!("CARGO_BIN_EXE_ferroreport"))
            .args(["serve", "--port", &port.to_string()])
            .env_remove("FERROREPORT_TOKEN")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let server = Server(child, port);
        for _ in 0..200 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return server;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the server did not start");
    }

    /// Everything the server answers to `request` before it closes the connection.
    fn ask(&self, request: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", self.1)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let (mut answer, mut buffer) = (Vec::new(), [0; 4096]);
        while let Ok(n @ 1..) = stream.read(&mut buffer) {
            answer.extend_from_slice(&buffer[..n]);
        }
        String::from_utf8_lossy(&answer).into_owned()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// RUSTSEC-2026-0730 and RUSTSEC-2026-0729, fixed in tiny_http 0.12.2.
#[test]
fn a_request_is_only_one_request() {
    let server = Server::start();
    let answers = |text: &str| text.matches("HTTP/1.1 ").count();

    let health = server.ask("GET /health HTTP/1.1\r\nHost: x\r\nX-Request-Id: r-1\r\nConnection: close\r\n\r\n");
    assert!(health.starts_with("HTTP/1.1 200") && health.contains("X-Request-Id: r-1\r\n"), "{health}");

    // A proxy that goes by the length sees one request with this body; a server that takes any
    // `Transfer-Encoding` for a chunked one sees an empty body and a second request.
    let body = "0\r\n\r\nGET /health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";
    let two = format!(
        "POST /render HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: identity\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let answer = server.ask(&two);
    assert!(answers(&answer) == 1 && answer.starts_with("HTTP/1.1 400"), "{answer}");

    // Line ends inside a header.
    for end in ["\n", "\r"] {
        let split = format!("GET /health HTTP/1.1\r\nHost: x\r\nX-Request-Id: a{end}X-More: b\r\nConnection: close\r\n\r\n");
        let answer = server.ask(&split);
        assert!(answers(&answer) == 1 && answer.starts_with("HTTP/1.1 400"), "{answer}");
    }
}
