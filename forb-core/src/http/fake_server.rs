//! A small HTTP server for tests.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
};

/// Gets the path and the body of a request, returning the status and the body to answer with.
pub(crate) type Answer = Box<dyn Fn(&str, &str) -> (u16, String) + Send>;

/// What the server needs to know of a request.
struct Request {
    path: String,
    /// The ETag of the version that the client has.
    etag: Option<String>,
    body: String,
}

/// A server that takes the place of real ones, with an ETag for each answer.
pub(crate) struct FakeServer {
    pub(crate) url: String,
    answer: Arc<Mutex<Answer>>,
    /// The path of every request.
    pub(crate) asked: Arc<Mutex<Vec<String>>>,
}

impl FakeServer {
    /// Starts the server on a free port, where it runs until the tests end.
    pub(crate) fn start(answer: Answer) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let answer = Arc::new(Mutex::new(answer));
        let asked = Arc::new(Mutex::new(Vec::new()));

        let (current_answer, all_asked) = (answer.clone(), asked.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let request = read_request(&mut stream);
                let (mut status, mut body) =
                    current_answer.lock().unwrap()(&request.path, &request.body);
                all_asked.lock().unwrap().push(request.path);
                let etag = etag(&body);
                if status == 200 && request.etag.as_ref() == Some(&etag) {
                    (status, body) = (304, String::new());
                }
                write!(
                    stream.get_mut(),
                    "HTTP/1.1 {status} X\r\nETag: {etag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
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

/// Reads one request, blocking.
fn read_request(stream: &mut BufReader<TcpStream>) -> Request {
    let mut line = String::new();
    stream.read_line(&mut line).unwrap();
    let path = line.split(' ').nth(1).unwrap_or_default().to_owned();
    let (mut length, mut etag) = (0, None);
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
            etag = Some(value.trim().to_owned());
        }
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).unwrap();
    Request {
        path,
        etag,
        body: String::from_utf8_lossy(&body).into_owned(),
    }
}

/// An ETag that's always the same for one answer.
fn etag(answer: &str) -> String {
    let mut hasher = DefaultHasher::new();
    answer.hash(&mut hasher);
    format!("\"{:x}\"", hasher.finish())
}
