// The API uses real Postgres and optional OpenFGA containers.
// A local Auth double serves the JWKS and the live user of each token, in the
// shape of GoTrue's `/user` reply. tests/api.rs and tests/gateway.rs include
// this file; the gateway tests also start a real `dogsled web`
// (common/dogsled.rs).
use std::time::{SystemTime, UNIX_EPOCH};
use std::{
    io::Write,
    net::SocketAddr,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Mutex,
};

use api::app::App;
use axum::http::StatusCode;
use axum_test::TestServer;
use jsonwebtoken::{
    Algorithm, EncodingKey, Header,
    jwk::{Jwk, JwkSet},
};
use loco_rs::{app::Hooks, boot::StartMode, environment::Environment};
use migration::Migrator;
use p256::pkcs8::EncodePrivateKey;
use rand_core::OsRng;
use dogsled_contract::CommonError;
use dogsled_contract::{Endpoint, Failure, endpoints::GetBoard};
use sea_orm::Database;
use sea_orm::prelude::Uuid;
use sea_orm_migration::MigratorTrait;
use serde_json::json;
use testcontainers::{compose::DockerCompose, core::WaitFor};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path},
};

/// The containers and the migrated database that every test shares.
struct Stack {
    database_url: String,
}

static STACK: tokio::sync::OnceCell<Stack> = tokio::sync::OnceCell::const_new();
// The Compose handle lives for the process. The containers stay until
// `moon run dev-reset`, so the next run starts fast.
static COMPOSE: Mutex<Option<DockerCompose>> = Mutex::new(None);

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// `dev-stack reset` removes `<slug>_test_<id>`. The id is the first 16 hex
/// digits of `git hash-object` of the canonical checkout path.
fn test_project() -> String {
    let root = root();
    let mut child = Command::new("git")
        .args(["hash-object", "--stdin"])
        .current_dir(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(root.to_str().unwrap().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let hash = String::from_utf8(output.stdout).unwrap();
    format!("dogsled_test_{}", hash.get(..16).unwrap())
}

async fn stack() -> &'static Stack {
    STACK
        .get_or_init(|| async {
            let mut compose = DockerCompose::with_local_client(&[
                root().join("apps/api/tests/docker-compose.yml")
            ])
            .with_project_name(test_project())
            .with_wait(false)
            .with_wait_for_service("db", WaitFor::healthcheck());

            compose.up().await.unwrap();
            let db = compose.service("db").unwrap();
            let database_url = format!(
                "postgres://dogsled:dogsled@{}:{}/dogsled",
                db.get_host().await.unwrap(),
                db.get_host_port_ipv4(5432).await.unwrap()
            );
            *COMPOSE.lock().unwrap() = Some(compose);
            let connection = Database::connect(&database_url).await.unwrap();
            Migrator::up(&connection, None).await.unwrap();
            Stack { database_url }
        })
        .await
}

/// A portal token file for an API whose gateway entrance is a closed port.
fn portal_token() -> PathBuf {
    let token = std::env::temp_dir().join(format!("gw-token-{}", std::process::id()));
    std::fs::write(&token, "test-portal-token\n").unwrap();
    token
}

/// The owner in `config/test.yaml`.
const OWNER: &str = "owner@example.test";

#[allow(
    dead_code,
    reason = "tests/api.rs reads only the token; tests/gateway.rs reads every field"
)]
struct User {
    id: String,
    email: String,
    token: String,
    /// Unix seconds.
    exp: u64,
}

/// One booted API with its real app router.
/// Each API owns its Auth double.
struct TestApi {
    server: TestServer,
    #[allow(dead_code, reason = "only tests/gateway.rs listens on a real socket")]
    router: axum::Router,
    auth: MockServer,
    /// The `iss` of every token: the public Auth address with `/auth/v1`.
    issuer: String,
    key: EncodingKey,
    kid: String,
}

impl TestApi {
    /// An API that knows Auth by the public `public` address, and calls the
    /// Auth double by its own address in `settings.auth_internal_base`.
    #[allow(dead_code, reason = "only tests/api.rs splits the Auth addresses")]
    async fn start_behind(public: &str) -> Self {
        Self::launch("127.0.0.1:9", &portal_token(), Some(public)).await
    }

    /// An API whose gateway entrance is a closed port.
    async fn start() -> Self {
        Self::start_with("127.0.0.1:9", &portal_token()).await
    }

    async fn start_with(entrance: &str, token_path: &std::path::Path) -> Self {
        Self::launch(entrance, token_path, None).await
    }

    /// Without `public`, the public Auth address is the double's own.
    async fn launch(entrance: &str, token_path: &std::path::Path, public: Option<&str>) -> Self {
        let stack = stack().await;
        let auth = MockServer::start().await;
        let secret = p256::SecretKey::random(&mut OsRng);
        let key = EncodingKey::from_ec_der(secret.to_pkcs8_der().unwrap().as_bytes());
        let kid = Uuid::new_v4().to_string();
        let mut jwk = Jwk::from_encoding_key(&key, Algorithm::ES256).unwrap();
        jwk.common.key_id = Some(kid.clone());
        Mock::given(method("GET"))
            .and(path("/auth/v1/.well-known/jwks.json"))
            .respond_with(ResponseTemplate::new(200).set_body_json(JwkSet { keys: vec![jwk] }))
            .mount(&auth)
            .await;
        let mut config = App::load_config(&Environment::Test).await.unwrap();
        config.database.uri = stack.database_url.clone();
        let settings = config.settings.as_mut().unwrap();
        let public = public.map_or_else(|| auth.uri(), str::to_owned);
        settings["supabase_url"] = json!(public);
        if public != auth.uri() {
            settings["auth_internal_base"] = json!(format!("{}/auth/v1", auth.uri()));
        }
        settings["gateway"]["entrance"] = json!(entrance);
        settings["gateway"]["token_path"] = json!(token_path);
        let boot = App::boot(StartMode::ServerOnly, &Environment::Test, config)
            .await
            .unwrap();
        let router = boot.router.unwrap();
        let server = TestServer::new(
            router
                .clone()
                .into_make_service_with_connect_info::<SocketAddr>(),
        )
        .unwrap();
        Self {
            server,
            router,
            auth,
            issuer: format!("{public}/auth/v1"),
            key,
            kid,
        }
    }

    /// The signed-in owner.
    #[allow(
        dead_code,
        reason = "tests/api.rs reaches no upstream, so it never admits the owner"
    )]
    async fn user(&self) -> User {
        self.sign_in(OWNER, 600).await
    }

    /// A signed-in user of `email` whose token expires in `lifetime` seconds.
    async fn sign_in(&self, email: &str, lifetime: u64) -> User {
        let id = Uuid::new_v4().to_string();
        let (token, exp) = self.token(&id, email, lifetime, confirmed(&id, email)).await;
        User {
            id,
            email: email.to_owned(),
            token,
            exp,
        }
    }

    /// An ES256 token of the test key with `email` in its claims, and its
    /// expiry. Auth answers `live` as the token's current user.
    async fn token(
        &self,
        id: &str,
        email: &str,
        lifetime: u64,
        live: serde_json::Value,
    ) -> (String, u64) {
        self.token_answered(
            id,
            email,
            lifetime,
            ResponseTemplate::new(200).set_body_json(live),
        )
        .await
    }

    /// An ES256 token as [`TestApi::token`] makes it, and its expiry. Auth
    /// answers the token's `/user` request with `reply`.
    async fn token_answered(
        &self,
        id: &str,
        email: &str,
        lifetime: u64,
        reply: ResponseTemplate,
    ) -> (String, u64) {
        let mut header_fields = Header::new(Algorithm::ES256);
        header_fields.kid = Some(self.kid.clone());
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let exp = now + lifetime;
        let claims = json!({
            "iss": self.issuer,
            "aud": "authenticated",
            "sub": id,
            "email": email,
            "exp": exp,
        });
        let token = jsonwebtoken::encode(&header_fields, &claims, &self.key).unwrap();
        Mock::given(method("GET"))
            .and(path("/auth/v1/user"))
            .and(header("authorization", format!("Bearer {token}")))
            .respond_with(reply)
            .mount(&self.auth)
            .await;
        (token, exp)
    }
}

/// GoTrue's `/user` reply for a user whose `email` is confirmed
/// (`internal/models/user.go` of supabase/auth v2.197.0).
fn confirmed(id: &str, email: &str) -> serde_json::Value {
    json!({
        "id": id,
        "aud": "authenticated",
        "role": "authenticated",
        "email": email,
        "email_confirmed_at": "2026-01-01T00:00:00Z",
    })
}

fn failure<E: Endpoint>(response: &axum_test::TestResponse) -> Failure<E::Error> {
    Failure::decode(response.status_code().as_u16(), Some(response.as_bytes()))
        .expect("response must match the endpoint error contract")
}
