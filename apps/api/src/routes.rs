use crate::{
    endpoint::EndpointRoutes,
    reply::{Reply, Success},
};
use axum::routing::post;
use dogsled_contract::{GetGreeting, Greeting};
use loco_rs::controller::Routes;

async fn greeting(crate::auth::Owner(owner): crate::auth::Owner) -> Reply<GetGreeting> {
    Ok(Success(Greeting {
        message: ["Hello", ", ", &owner.email, "!"].concat(),
    }))
}

/// The template's own routes. The gateway's routes are in `crate::gateway`.
pub fn routes() -> Routes {
    Routes::new()
        .endpoint::<GetGreeting, _, _>(greeting)
        .add("/api/auth/send-email", post(crate::send_email::send))
}
