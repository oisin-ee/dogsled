use crate::{
    endpoint::EndpointRoutes,
    reply::{Reply, Success},
};
use axum::routing::post;
use dogsled_contract::{GetGreeting, Greeting};
use loco_rs::controller::Routes;

async fn greeting(auth: crate::auth::Auth) -> Reply<GetGreeting> {
    Ok(Success(Greeting {
        message: ["Hello", ", ", &auth.email, "!"].concat(),
    }))
}

pub fn routes() -> Routes {
    Routes::new()
        .endpoint::<GetGreeting, _, _>(greeting)
        .add("/api/auth/send-email", post(crate::send_email::send))
}
