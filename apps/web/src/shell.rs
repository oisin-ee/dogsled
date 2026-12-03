//! The shell runs the core in the page: it sends events, performs the core's
//! effects, and keeps the view signal current.
use std::rc::Rc;

use crux_core::{Core, Resolvable};
use dioxus::{core::spawn_forever, prelude::*};
use gloo_timers::future::sleep;

use dogsled_core::{AuthOperation, AuthResult};

use crate::auth::{self, Auth, RETRY_DELAY, Refreshed};

use dogsled_core::{Effect, Event, Sample, ViewModel};

use crate::{config::Config, http};

#[derive(Clone)]
pub struct Shell(Rc<Inner>);

struct Inner {
    core: Core<Sample>,
    view: Signal<ViewModel>,
    auth: Auth,
    http: reqwest::Client,
    api_url: String,
}

impl Shell {
    /// Starts the core and the session. Call it once, before the router reads
    /// the address.
    pub fn start(view: Signal<ViewModel>) -> Self {
        let config = Config::from_build();
        let redirect = auth::take_redirect();

        let shell = Self(Rc::new(Inner {
            core: Core::new(),
            view,
            auth: Auth::new(&config),
            http: reqwest::Client::new(),
            api_url: config.api_url,
        }));
        shell.dispatch(Event::Start {
            api_url: shell.0.api_url.clone(),
        });
        let session = shell.clone();
        spawn_forever(async move {
            let token = session.0.auth.restore(redirect).await;
            let signed_in = token.is_some();
            session.session(token);
            if signed_in {
                session.keep_fresh().await;
            }
        });
        shell
    }

    #[expect(
        dead_code,
        reason = "only the sample sign-in screen reads it until F2-C"
    )]
    pub fn view(&self) -> Signal<ViewModel> {
        self.0.view
    }

    pub fn dispatch(&self, event: Event) {
        let effects = self.0.core.process_event(event);
        self.process(effects);
    }

    fn session(&self, token: Option<String>) {
        self.dispatch(Event::Session {
            token,
            api_url: self.0.api_url.clone(),
        });
    }

    /// Refreshes the session until it ends.
    async fn keep_fresh(&self) {
        while let Some(wait) = self.0.auth.until_refresh().await {
            sleep(wait).await;
            match self.0.auth.refresh().await {
                Refreshed::Token(token) => self.session(Some(token)),
                Refreshed::Ended => {
                    self.session(None);
                    return;
                }
                Refreshed::Retry => sleep(RETRY_DELAY).await,
            }
        }
    }

    fn process(&self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Render(_) => {
                    let mut view = self.0.view;
                    view.set(self.0.core.view());
                }
                Effect::Auth(mut request) => {
                    let shell = self.clone();
                    // The root scope owns effect tasks, so they outlive the
                    // component whose event started them.
                    spawn_forever(async move {
                        let result = shell.auth(&request.operation).await;
                        shell.resolve(&mut request, result);
                    });
                }
                Effect::Http(mut request) => {
                    let shell = self.clone();
                    spawn_forever(async move {
                        let result = http::send(&shell.0.http, &request.operation).await;
                        shell.resolve(&mut request, result);
                    });
                }
            }
        }
    }

    async fn auth(&self, operation: &AuthOperation) -> AuthResult {
        match operation {
            AuthOperation::SendMagicLink { email } => self.0.auth.send_magic_link(email).await,
            AuthOperation::SignOut => {
                let result = self.0.auth.sign_out().await;
                if matches!(result, AuthResult::Ok) {
                    self.session(None);
                }
                result
            }
        }
    }

    fn resolve<Output>(&self, request: &mut impl Resolvable<Output>, output: Output) {
        match self.0.core.resolve(request, output) {
            Ok(effects) => self.process(effects),
            Err(error) => tracing::error!("The core rejected an effect result: {error}"),
        }
    }
}
