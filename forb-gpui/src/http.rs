//! Lets GPUI load pictures from websites through Forb's own connection.

use forb_core::Forb;
use futures::{FutureExt, future::BoxFuture};
use gpui_kit::Result;
use http_client::{
    AsyncBody, HttpClient, Url,
    http::{HeaderValue, Request, Response},
};

/// What GPUI loads pictures with.
pub(crate) struct Pictures(pub(crate) Forb);

impl HttpClient for Pictures {
    /// Nothing, as Forb's own connection has one.
    fn user_agent(&self) -> Option<&HeaderValue> {
        None
    }

    /// Nothing, as Forb's own connection uses the player's.
    fn proxy(&self) -> Option<&Url> {
        None
    }

    /// Loads the picture at the request's address.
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
