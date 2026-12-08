use async_trait::async_trait;
use axum::Router as AxumRouter;
use loco_rs::{
    Result,
    app::{AppContext, Hooks, Initializer},
    bgworker::Queue,
    boot::{BootResult, StartMode, create_app},
    config::Config,
    controller::{
        AppRoutes,
        middleware::{self, MiddlewareLayer},
    },
    environment::Environment,
    task::Tasks,
};
use migration::Migrator;
use std::path::Path;
use std::sync::Arc;

pub struct App;
struct AuthInitializer;
#[async_trait]
impl Initializer for AuthInitializer {
    fn name(&self) -> String {
        "supabase".into()
    }
    async fn before_run(&self, ctx: &AppContext) -> Result<()> {
        let settings = ctx
            .config
            .settings
            .as_ref()
            .ok_or_else(|| loco_rs::Error::Message("Auth settings missing".into()))?;
        let read = |key| {
            settings
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| loco_rs::Error::Message(format!("{key} missing")))
        };
        // `auth_internal_base` is optional: dev and test call the public issuer.
        let internal = settings
            .get("auth_internal_base")
            .map(|_| read("auth_internal_base"))
            .transpose()?;
        ctx.shared_store.insert(Arc::new(crate::auth::Supabase::new(
            &read("supabase_url")?,
            internal.as_deref(),
            read("publishable_key")?,
        )?));
        // A bad hook secret or sender stops the start, not the first sign-in.
        crate::send_email::check_secret(ctx)?;
        crate::send_email::sender(ctx)?;
        let smtp = ctx
            .config
            .mailer
            .as_ref()
            .and_then(|mailer| mailer.smtp.as_ref());
        if smtp
            .and_then(|smtp| smtp.auth.as_ref())
            .is_some_and(|auth| auth.user.trim().is_empty() || auth.password.trim().is_empty())
        {
            return Err(loco_rs::Error::Message(
                "mailer.smtp.auth has an empty user or password".into(),
            ));
        }
        // The portal token is read at each start, so a new token needs a restart.
        ctx.shared_store
            .insert(Arc::new(crate::gateway::Gateway::load(Some(settings))?));
        Ok(())
    }
}
#[async_trait]
impl Hooks for App {
    fn app_name() -> &'static str {
        env!("CARGO_CRATE_NAME")
    }
    fn app_version() -> String {
        env!("CARGO_PKG_VERSION").into()
    }
    async fn boot(
        mode: StartMode,
        environment: &Environment,
        config: Config,
    ) -> Result<BootResult> {
        create_app::<Self, Migrator>(mode, environment, config).await
    }
    /// Loco's logger, with WebSocket wire traces capped at `warn`
    /// (see `crate::logging`).
    fn init_logger(ctx: &AppContext) -> Result<bool> {
        crate::logging::init::<Self>(&ctx.config.logger)?;
        Ok(true)
    }
    async fn after_context(ctx: AppContext) -> Result<AppContext> {
        // reqwest takes its TLS crypto from the process provider (see Cargo.toml).
        // Every command builds its context here: the server, the seed and the
        // tasks. `start` never calls `boot`, so the provider cannot be installed
        // there. The tests build one context per case in one process: a later
        // case finds the provider installed, which is the wanted state, so the
        // error is dropped.
        drop(rustls::crypto::ring::default_provider().install_default());
        Ok(ctx)
    }
    async fn initializers(_ctx: &AppContext) -> Result<Vec<Box<dyn Initializer>>> {
        let initializers: Vec<Box<dyn Initializer>> = vec![Box::new(AuthInitializer)];
        Ok(initializers)
    }
    fn routes(_ctx: &AppContext) -> AppRoutes {
        AppRoutes::with_default_routes()
            .add_route(crate::routes::routes())
            .add_route(crate::gateway::routes())
    }
    /// A request that no route matches goes to the gateway: a bundle asset
    /// upstream, or the gateway's own 404 or 405.
    async fn before_routes(_ctx: &AppContext) -> Result<AxumRouter<AppContext>> {
        Ok(AxumRouter::new().fallback(crate::gateway::fallback))
    }
    fn middlewares(ctx: &AppContext) -> Vec<Box<dyn MiddlewareLayer>> {
        let mut stack = middleware::default_middleware_stack(ctx);
        // Loco's development fallback would replace the gateway's.
        stack.retain(|layer| layer.name() != "fallback");
        // The first layer is the innermost, so every Loco layer, such as CORS,
        // also wraps a fault response.
        if let Some(faults) = crate::dev_faults::middleware(&ctx.environment) {
            stack.insert(0, Box::new(faults));
        }
        stack
    }
    async fn connect_workers(_ctx: &AppContext, _queue: &Queue) -> Result<()> {
        Ok(())
    }
    fn register_tasks(_tasks: &mut Tasks) {}
    async fn truncate(_ctx: &AppContext) -> Result<()> {
        Ok(())
    }
    async fn seed(_ctx: &AppContext, _base: &Path) -> Result<()> {
        // The sample signs up through Auth. It has no fixture personas or MFA seed.
        Ok(())
    }
}
