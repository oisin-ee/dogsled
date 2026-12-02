use crate::reply;

/// Only functions whose reply belongs to E may register as E.
pub trait EndpointHandler<E: dogsled_contract::Endpoint, T>:
    axum::handler::Handler<T, loco_rs::app::AppContext>
{
}

macro_rules! endpoint_handler {
    ($($arg:ident),*) => {
        impl<E, F, Fut, M, $($arg,)*> EndpointHandler<E, (M, $($arg,)*)> for F
        where
            E: dogsled_contract::Endpoint,
            F: FnOnce($($arg),*) -> Fut + Clone + Send + Sync + 'static
                + axum::handler::Handler<(M, $($arg,)*), loco_rs::app::AppContext>,
            Fut: std::future::Future<Output = reply::Reply<E>> + Send,
        {}
    };
}

endpoint_handler!();
endpoint_handler!(T1);
endpoint_handler!(T1, T2);
endpoint_handler!(T1, T2, T3);
endpoint_handler!(T1, T2, T3, T4);
endpoint_handler!(T1, T2, T3, T4, T5);
endpoint_handler!(T1, T2, T3, T4, T5, T6);
endpoint_handler!(T1, T2, T3, T4, T5, T6, T7);
endpoint_handler!(T1, T2, T3, T4, T5, T6, T7, T8);
endpoint_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9);
endpoint_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10);
endpoint_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11);
endpoint_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12);
endpoint_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13);
endpoint_handler!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14);
endpoint_handler!(
    T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15
);
endpoint_handler!(
    T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16
);

/// Register handlers from `dogsled_contract` endpoint declarations.
pub trait EndpointRoutes {
    /// Route `E::METHOD` on `E::PATH` to a handler with exactly `Reply<E>`.
    ///
    /// A raw response is not an endpoint reply:
    /// ```compile_fail
    /// use api::endpoint::EndpointRoutes;
    /// use axum::response::{IntoResponse, Response};
    /// use loco_rs::controller::Routes;
    /// async fn raw() -> Response { axum::http::StatusCode::OK.into_response() }
    /// let _ = Routes::new().endpoint::<dogsled_contract::GetGreeting, _, _>(raw);
    /// ```
    ///
    /// An otherwise valid typed handler cannot register for another endpoint:
    /// ```compile_fail
    /// use api::{endpoint::EndpointRoutes, reply::{Reply, Success}};
    /// use loco_rs::controller::Routes;
    /// use dogsled_contract::{Endpoint, GetGreeting, Greeting, Method, NoError};
    /// struct Other;
    /// impl Endpoint for Other {
    ///     const METHOD: Method = Method::Get;
    ///     const PATH: &'static str = "/other";
    ///     type Path = (); type Query = (); type Body = ();
    ///     type Response = Greeting; type Error = NoError;
    /// }
    /// async fn greeting() -> Reply<GetGreeting> { Ok(Success(Greeting { message: "Hello".into() })) }
    /// let _ = Routes::new().endpoint::<Other, _, _>(greeting);
    /// ```
    ///
    /// ```
    /// use api::{endpoint::EndpointRoutes, reply::{Reply, Success}};
    /// use loco_rs::controller::Routes;
    /// use dogsled_contract::{GetGreeting, Greeting};
    /// async fn greeting() -> Reply<GetGreeting> { Ok(Success(Greeting { message: "Hello".into() })) }
    /// let _ = Routes::new().endpoint::<GetGreeting, _, _>(greeting);
    /// ```
    #[must_use]
    fn endpoint<E, H, T>(self, handler: H) -> Self
    where
        E: dogsled_contract::Endpoint,
        H: EndpointHandler<E, T>,
        T: 'static;
}

impl EndpointRoutes for loco_rs::controller::Routes {
    fn endpoint<E, H, T>(self, handler: H) -> Self
    where
        E: dogsled_contract::Endpoint,
        H: EndpointHandler<E, T>,
        T: 'static,
    {
        use axum::routing::{delete, get, patch, post, put};
        use dogsled_contract::Method;
        let method = match E::METHOD {
            Method::Get => get(handler),
            Method::Post => post(handler),
            Method::Put => put(handler),
            Method::Patch => patch(handler),
            Method::Delete => delete(handler),
        };
        self.add(E::PATH, method)
    }
}
