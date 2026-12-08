use crux_core::{
    App, Command,
    macros::effect,
    render::{self, RenderOperation},
};
use dogsled_contract::{GetGreeting, Greeting, NoError};
use facet::Facet;
use serde::{Deserialize, Serialize};

mod api_request;
/// The `Dogsled` app. The template's `Sample` below stays until the shells move to it.
pub mod app;
pub mod ffi;
pub mod live;
mod logging;
mod messages;

pub mod region;
mod request_failure;

use region::Submission;
use region::{Recovery, Region, region, settle};
use request_failure::RequestFailure;

pub use app::Dogsled;

#[derive(Facet, Debug, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum AuthOperation {
    SendMagicLink { email: String },
    SignOut,
}
#[derive(Facet, Debug, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum AuthResult {
    Ok,
    Err(String),
}
impl crux_core::capability::Operation for AuthOperation {
    type Output = AuthResult;
}

#[derive(Facet, Debug, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum Event {
    SignIn(String),
    Session {
        token: Option<String>,
        api_url: String,
    },
    SignOut,
    RefreshGreeting,
    Recover(Recovery),

    #[serde(skip)]
    #[facet(skip)]
    AuthDone {
        #[facet(opaque)]
        epoch: u64,
        sign_out: bool,
        #[facet(opaque)]
        result: AuthResult,
    },
    #[serde(skip)]
    #[facet(skip)]
    Loaded {
        #[facet(opaque)]
        epoch: u64,
        #[facet(opaque)]
        result: Result<Greeting, RequestFailure<NoError>>,
    },
    Start {
        api_url: String,
    },
}

#[effect(facet_typegen)]
pub enum Effect {
    Auth(AuthOperation),
    Http(crux_http::protocol::HttpRequest),
    Render(RenderOperation),
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GreetingData {
    pub message: String,
}
region!(GreetingRegion, GreetingData);

#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum SignInOutcome {
    #[default]
    None,
    Sent(String),
}

#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum Screen {
    #[default]
    Home,
}

#[derive(Default)]
pub struct Model {
    token: Option<String>,
    epoch: u64,
    api_url: String,
    sign_in_email: String,
    greeting_request: Option<u64>,

    view: ViewModel,
}

#[derive(Facet, Debug, Clone, Default, Serialize, Deserialize)]
pub struct ViewModel {
    pub signed_in: bool,
    pub screen: Screen,
    pub greeting: GreetingRegion,
    pub sign_in: Submission,
    pub sign_in_outcome: SignInOutcome,
    pub sign_out: Submission,
}

#[derive(Default)]
pub struct Sample;
impl App for Sample {
    type Event = Event;
    type Model = Model;
    type ViewModel = ViewModel;
    type Effect = Effect;

    fn update(&self, event: Event, model: &mut Model) -> Command<Effect, Event> {
        match event {
            Event::Start { api_url } => {
                model.api_url = api_url;
                model.epoch = model.epoch.wrapping_add(1);
                model.greeting_request = None;
                model.view.greeting = GreetingRegion::default();
                greeting(model)
            }
            Event::RefreshGreeting => greeting(model),
            Event::Recover(recovery) => recover(model, recovery),
            Event::SignIn(email) => sign_in(model, email),
            Event::SignOut => sign_out(model),
            Event::Session { token, api_url } => {
                model.epoch = model.epoch.wrapping_add(1);
                model.token = token;
                model.greeting_request = None;
                model.api_url = api_url;
                model.view = ViewModel {
                    signed_in: model.token.is_some(),
                    ..Default::default()
                };
                model.sign_in_email.clear();
                if model.token.is_some() {
                    greeting(model)
                } else {
                    render::render()
                }
            }
            Event::AuthDone {
                epoch,
                sign_out,
                result,
            } => {
                if epoch != model.epoch {
                    return Command::done();
                }
                let state = if sign_out {
                    &mut model.view.sign_out
                } else {
                    &mut model.view.sign_in
                };
                match result {
                    AuthResult::Ok => {
                        *state = Submission::Idle;
                        if sign_out {
                            model.epoch = model.epoch.wrapping_add(1);
                            model.token = None;
                            model.greeting_request = None;
                            model.view = ViewModel::default();
                        } else {
                            model.view.sign_in_outcome =
                                SignInOutcome::Sent(messages::LINK_SENT.into());
                        }
                    }
                    AuthResult::Err(cause) => {
                        *state = Submission::Failed(messages::auth(
                            if sign_out {
                                Region::SignOut
                            } else {
                                Region::SignIn
                            },
                            cause,
                        ));
                    }
                }
                render::render()
            }
            Event::Loaded { epoch, result } => {
                if epoch != model.epoch || model.greeting_request != Some(epoch) {
                    return Command::done();
                }
                model.greeting_request = None;
                settle(
                    &mut model.view.greeting,
                    result
                        .map(|greeting| GreetingData {
                            message: greeting.message,
                        })
                        .map_err(|failure| {
                            messages::request_error(
                                failure,
                                Region::Greeting,
                                |never| match never {},
                            )
                        }),
                );
                render::render()
            }
        }
    }

    fn view(&self, model: &Model) -> ViewModel {
        model.view.clone()
    }
}

fn sign_in(model: &mut Model, email: String) -> Command<Effect, Event> {
    if model.token.is_some() || matches!(model.view.sign_in, Submission::Pending) {
        return Command::done();
    }
    model.sign_in_email = email.clone();
    model.view.sign_in = Submission::Pending;
    model.view.sign_in_outcome = SignInOutcome::None;
    let epoch = model.epoch;
    Command::request_from_shell(AuthOperation::SendMagicLink { email })
        .then_send(move |result| Event::AuthDone {
            epoch,
            sign_out: false,
            result,
        })
        .and(render::render())
}

fn sign_out(model: &mut Model) -> Command<Effect, Event> {
    if matches!(model.view.sign_out, Submission::Pending) {
        return Command::done();
    }
    model.view.sign_out = Submission::Pending;
    let epoch = model.epoch;
    Command::request_from_shell(AuthOperation::SignOut)
        .then_send(move |result| Event::AuthDone {
            epoch,
            sign_out: true,
            result,
        })
        .and(render::render())
}

fn greeting(model: &mut Model) -> Command<Effect, Event> {
    let Some(token) = &model.token else {
        return Command::done();
    };
    if model.greeting_request.is_some() {
        return Command::done();
    }
    model.view.greeting.begin_refresh();
    let epoch = model.epoch;
    model.greeting_request = Some(epoch);
    api_request::request::<GetGreeting, _, _>(
        &model.api_url,
        Some(token),
        &(),
        &(),
        &(),
        move |result| Event::Loaded { epoch, result },
    )
    .and(render::render())
}

fn recover(model: &mut Model, recovery: Recovery) -> Command<Effect, Event> {
    match recovery {
        Recovery::Retry(Region::Greeting) => greeting(model),
        Recovery::Retry(Region::SignIn) => sign_in(model, model.sign_in_email.clone()),
        Recovery::Retry(Region::SignOut) => sign_out(model),
        // The regions of the `Dogsled` app; the sample has none of them.
        Recovery::Retry(Region::Board | Region::Live) => Command::done(),
        Recovery::SignOut => Command::event(Event::SignOut),
        Recovery::SignIn => {
            model.epoch = model.epoch.wrapping_add(1);
            model.token = None;
            model.greeting_request = None;
            model.sign_in_email.clear();
            model.view = ViewModel::default();
            sign_out(model)
        }

        Recovery::LoadLatest(_) => Command::done(),
        Recovery::GoBack => {
            model.view.screen = Screen::Home;

            render::render()
        }
    }
}

#[cfg(test)]
mod region_shape_tests;
#[cfg(test)]
mod test_shell;
#[cfg(test)]
mod tests;
