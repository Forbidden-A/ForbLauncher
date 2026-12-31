//! Calls to APIs, whose answers are small enough to read at once.

/// The header that CurseForge wants its key in.
pub(crate) const CURSEFORGE_HEADER: &str = "x-api-key";

/// The most bytes an answer may have, as the list of a big modpack has a few MB.
const MAX_ANSWER: u64 = 64 * 1024 * 1024;

/// What a call to an API sends, as a POST if nothing else is said.
pub(crate) enum ApiBody {
    /// Nothing, which makes the call a GET.
    None,
    Form(Vec<(&'static str, String)>),
    Json(serde_json::Value),
    /// A form with one picture.
    FormWithPng {
        fields: Vec<(&'static str, String)>,
        /// The picture's field, its name and what's in it.
        png: (&'static str, String, Vec<u8>),
    },
    /// Like `Json`, but makes the call a PUT.
    Put(serde_json::Value),
    /// Makes the call a DELETE.
    Delete,
}

/// A call to an API, without `Debug` since it usually holds a secret.
pub(crate) struct ApiRequest {
    pub(crate) origin: String,
    pub(crate) headers: Vec<(&'static str, String)>,
    pub(crate) body: ApiBody,
}

/// An API's whole answer, also without `Debug` as it can hold a secret.
pub(crate) struct ApiResponse {
    pub(crate) status: u16,
    pub(crate) body: String,
}

/// The value of `Content-Type` and the body of a form with a picture.
fn multipart(
    fields: &[(&str, String)],
    (png_field, name, bytes): &(&str, String, Vec<u8>),
) -> (String, Vec<u8>) {
    let boundary = format!("forb-{:016x}{:016x}", fastrand::u64(..), fastrand::u64(..));
    let mut body = Vec::new();
    for (field, value) in fields {
        let head = format!("Content-Disposition: form-data; name=\"{field}\"");
        body.extend(format!("--{boundary}\r\n{head}\r\n\r\n{value}\r\n").bytes());
    }
    let name = name.replace(['"', '\r', '\n'], "_");
    let head = format!("Content-Disposition: form-data; name=\"{png_field}\"; filename=\"{name}\"");
    let png_type = "Content-Type: image/png";
    body.extend(format!("--{boundary}\r\n{head}\r\n{png_type}\r\n\r\n").bytes());
    body.extend(bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

/// Sends a request and reads the whole answer, whatever its status is, blocking.
pub(super) fn send_api_request(
    agent: &ureq::Agent,
    request: ApiRequest,
) -> Result<ApiResponse, ureq::Error> {
    let ApiRequest {
        origin,
        headers,
        body,
    } = request;
    let mut response = match body {
        ApiBody::None => with_headers(agent.get(&origin), headers).call()?,
        ApiBody::Delete => with_headers(agent.delete(&origin), headers).call()?,
        ApiBody::Form(fields) => with_headers(agent.post(&origin), headers).send_form(fields)?,
        ApiBody::Json(json) => with_headers(agent.post(&origin), headers)
            .header("Content-Type", "application/json")
            .send(json.to_string())?,
        ApiBody::Put(json) => with_headers(agent.put(&origin), headers)
            .header("Content-Type", "application/json")
            .send(json.to_string())?,
        ApiBody::FormWithPng { fields, png } => {
            let (content_type, form) = multipart(&fields, &png);
            with_headers(agent.post(&origin), headers)
                .header("Content-Type", content_type)
                .send(form.as_slice())?
        }
    };

    let answer = response.body_mut().with_config().limit(MAX_ANSWER);
    Ok(ApiResponse {
        body: answer.read_to_string()?,
        status: response.status().as_u16(),
    })
}

/// Adds `headers` and that the answer should be JSON, without following redirects if one of them
/// is the key for CurseForge.
fn with_headers<B>(
    request: ureq::RequestBuilder<B>,
    headers: Vec<(&'static str, String)>,
) -> ureq::RequestBuilder<B> {
    let mut request = request.header("Accept", "application/json");
    // ureq would send the key along to any host.
    if headers.iter().any(|(name, _)| *name == CURSEFORGE_HEADER) {
        request = request.config().max_redirects(0).build();
    }
    headers.into_iter().fold(request, |request, (name, value)| {
        request.header(name, value)
    })
}
