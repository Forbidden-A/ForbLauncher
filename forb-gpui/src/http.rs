//! Lets GPUI load pictures from websites through Forb's own connection.

use forb_core::Forb;
use futures::{FutureExt, future::BoxFuture};
use gpui_kit::Result;
use http_client::{
    AsyncBody, HttpClient, Url,
    http::{HeaderValue, Request, Response},
};

pub(crate) struct Pictures(pub(crate) Forb);

impl HttpClient for Pictures {
    fn user_agent(&self) -> Option<&HeaderValue> {
        None
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(&self, request: Request<AsyncBody>) -> BoxFuture<'static, Result<Response<AsyncBody>>> {
        let forb = self.0.clone();
        let address = request.uri().to_string();
        async move {
            let picture = forb.fetch_picture(&address).await?;
            Ok(Response::builder().status(200).body(picture.into())?)
        }
        .boxed()
    }
}
