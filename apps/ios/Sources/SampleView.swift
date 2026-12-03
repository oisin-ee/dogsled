import App
import Inject
import SwiftUI

struct SampleView: View {
    let core: CoreRuntime
    @State private var email = ""
    @FocusState private var inputFocused: Bool
    @ObserveInjection var injection

    var body: some View {
        Form {
            Section {
                Text(Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? "Sample")
                    .font(.brandDisplay(.largeTitle))
                    .accessibilityAddTraits(.isHeader)
                Text(core.view.signedIn ? "You are signed in" : "Sign in")
                    .font(.title2)
                    .accessibilityAddTraits(.isHeader)
                    .onTapGesture { inputFocused = false }
            }
            sessionContent { Section { greeting } }
            if let failure = core.failure {
                Section {
                    InlineErrorView(title: failure) { EmptyView() }
                }
            }
        }
        .tint(Color.brandPrimary)
        .enableInjection()
        .task(id: requiresSignIn) {
            if requiresSignIn { recover(.signIn) }
        }
    }

    @ViewBuilder private func sessionContent<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        if core.view.signedIn {
            switch core.view.screen {
            case .home:
                content()
            }
            Section {
                Button("Sign out", role: .destructive) { core.dispatch(.signOut) }
                    .accessibilityIdentifier("sign-out")
                    .disabled(core.view.signOut == .pending)
            }
        } else {
            Section {
                TextField("Email", text: $email)
                    .keyboardType(.emailAddress)
                    .textContentType(.emailAddress)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("email")
                    .focused($inputFocused)
                    .disabled(core.view.signIn == .pending)
                Button("Send sign-in link") { core.dispatch(.signIn(email)) }
                    .accessibilityIdentifier("send-sign-in-link")
                    .disabled(core.view.signIn == .pending || email.isEmpty)
                SubmissionStatus(submission: core.view.signIn, recover: recover)
                switch core.view.signInOutcome {
                case .none:
                    EmptyView()
                case let .sent(message):
                    Text(message)
                        .foregroundStyle(.secondary)
                        .accessibilityIdentifier("status")
                }
            }
        }
        if core.view.signOut != .idle {
            Section {
                SubmissionStatus(submission: core.view.signOut, recover: recover)
            }
        }
    }

    private var requiresSignIn: Bool {
        let greetingRequiresSignIn: Bool
        switch core.view.greeting {
        case .loading: greetingRequiresSignIn = false
        case let .failed(error): greetingRequiresSignIn = error.requiresSignIn
        case let .ready(_, refresh): greetingRequiresSignIn = refresh.requiresSignIn
        }
        return greetingRequiresSignIn || core.view.signIn.requiresSignIn || core.view.signOut.requiresSignIn
    }

    private func recover(_ recovery: Recovery) {
        core.dispatch(.recover(recovery))
    }

    @ViewBuilder private var greeting: some View {
        switch core.view.greeting {
        case .loading:
            ProgressView().accessibilityLabel("Loading greeting")
        case let .failed(error):
            RequestErrorView(error: error, recover: recover)
        case let .ready(data, refresh):
            Text(data.message)
                .foregroundStyle(.secondary)
                .accessibilityIdentifier("status")
            RefreshNotice(refresh: refresh, recover: recover)
        }
        Button("Refresh greeting") { core.dispatch(.refreshGreeting) }
            .accessibilityIdentifier("refresh-greeting")
            .disabled(greetingPending)
    }

    private var greetingPending: Bool {
        switch core.view.greeting {
        case .loading:
            return true
        case .failed:
            return false
        case let .ready(_, refresh):
            return refresh == .refreshing
        }
    }
}
