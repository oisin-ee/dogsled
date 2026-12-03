use axum::routing::post;
use loco_rs::controller::Routes;

/// The API's own routes. The gateway's routes are in `crate::gateway`.
pub fn routes() -> Routes {
    Routes::new().add("/api/auth/send-email", post(crate::send_email::send))
}
