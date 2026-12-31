//! A small HTTP server for tests.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    thread,
};

/// The path and body of each request, and the status and body to answer with.
pub(crate) type Answer = Box<dyn Fn(&str, &str) -> (u16, String) + Send>;

/// A server that takes the place of real ones, with an ETag for each good answer.
pub(crate) struct FakeServer {
    pub(crate) url: String,
    answer: Arc<Mutex<Answer>>,
    /// The path of every request.
    pub(crate) asked: Arc<Mutex<Vec<String>>>,
}

impl FakeServer {
    /// Starts the server on a free port.
    pub(crate) fn start(answer: Answer) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let answer = Arc::new(Mutex::new(answer));
        let asked = Arc::new(Mutex::new(Vec::new()));

        let server = (answer.clone(), asked.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                let path = line.split(' ').nth(1).unwrap_or_default().to_owned();
                let mut length = 0;
                let mut known = None;
                loop {
                    line.clear();
                    stream.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    let header = line.to_ascii_lowercase();
                    if let Some(value) = header.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    if let Some(value) = header.strip_prefix("if-none-match:") {
                        known = Some(value.trim().to_owned());
                    }
                }
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();

                let (mut status, mut answer) =
                    server.0.lock().unwrap()(&path, &String::from_utf8_lossy(&body));
                server.1.lock().unwrap().push(path);
                let etag = etag(&answer);
                if status == 200 && known.as_ref() == Some(&etag) {
                    (status, answer) = (304, String::new());
                }
                write!(
                    stream.get_mut(),
                    "HTTP/1.1 {status} X\r\nETag: {etag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                )
                .unwrap();
            }
        });
        Self { url, answer, asked }
    }

    /// Answers differently from now on.
    pub(crate) fn answer_with(
        &self,
        answer: impl Fn(&str, &str) -> (u16, String) + Send + 'static,
    ) {
        *self.answer.lock().unwrap() = Box::new(answer);
    }
}

/// An ETag that's always the same for one answer.
fn etag(answer: &str) -> String {
    let mut hasher = DefaultHasher::new();
    answer.hash(&mut hasher);
    format!("\"{:x}\"", hasher.finish())
}
