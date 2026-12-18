// shared by the unit tests in src/tests.rs and the tests of the binary in tests/cli.rs
#![allow(dead_code)]

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::{env, process};

pub const MORE_PAGES: &str = "X-WP-Total: 250\r\nX-WP-TotalPages: 3\r\n";
pub const TWO_PAGES: &str = "X-WP-Total: 150\r\nX-WP-TotalPages: 2\r\n";
pub const RETRY_SOON: &str = "Retry-After: 1\r\n";
pub const RETRY_AFTER_TOO_LONG: &str = "Retry-After: 600\r\n";
pub const ONE_PAGE: &str = "X-WP-Total: 1\r\nX-WP-TotalPages: 1\r\n";

// answers one request per reply, in order, as (status line, extra headers, body)
// and returns its base URL along with the request lines it received
pub fn serve(
    replies: Vec<(&'static str, &'static str, &'static str)>,
) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let received = requests.clone();
    thread::spawn(move || {
        for (status_line, headers, body) in replies {
            let (mut stream, _) = listener.accept().unwrap();
            received
                .lock()
                .unwrap()
                .push(read_request_line(&mut stream));
            let response = format!(
                "HTTP/1.1 {status_line}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
        // anything requested after the last reply is recorded and answered with a 404,
        // so that an unexpected request fails a test quickly instead of hanging
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            received
                .lock()
                .unwrap()
                .push(read_request_line(&mut stream));
            let _ = stream.write_all(UNEXPECTED.as_bytes());
        }
    });
    (base_url, requests)
}
const UNEXPECTED: &str = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

fn read_request_line(stream: &mut TcpStream) -> String {
    let mut request = Vec::new();
    let mut buffer = [0; 1024];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => request.extend_from_slice(&buffer[..n]),
        }
    }
    let request = String::from_utf8_lossy(&request);
    request.lines().next().unwrap_or("").to_string()
}

// the URL of a local port that nothing listens on, so connecting to it is refused at once
pub fn closed_port_url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    format!("http://{}", listener.local_addr().unwrap())
}

// a new empty directory for each test that needs one, removed when the test ends
pub struct TestDir(PathBuf);
impl TestDir {
    pub fn new() -> TestDir {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("wpskim-test-{}-{id}", process::id()));
        fs::create_dir_all(&path).unwrap();
        TestDir(path)
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
