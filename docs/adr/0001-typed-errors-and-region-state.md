# Typed endpoint errors and region state

## Status

Accepted. The wire contract, server adapters, core regions, and three shell renderers share this model.

## Context

Bare HTTP statuses do not describe a failure. Separate data, loading flags, and error strings permit contradictory states.

The contract owns error cases and wire bodies. The core owns state, error copy, recovery actions, and keep-or-clear policy. Shells choose handling through generated cases.

## Decisions

1. The template adopts Rondo ADR 0023, limited to the samples. Rondo-specific domain bodies are not part of this contract.
2. Recovery has five cases: `Retry(Region)`, `LoadLatest(Region)`, `SignIn`, `GoBack`, and `SignOut`, in that order. `SignOut` uses the existing sign-out owner.
3. The user starts each retry. The core never retries a request automatically.
4. Samples cover common errors, declared domain errors, retained data after refresh failure, writes, and development faults. Revision conflicts select `LoadLatest`. Denied or missing note details select `GoBack`.
5. One core module, `messages.rs`, owns plain English error copy and recovery labels. This decision does not add localization.
6. Four guards protect the model: typed route registration, ast-grep policy, exhaustive shell matches, and a ViewModel shape test.

## Wire contract and server

`ErrorBody` owns each status. Enums use default serde external tagging, such as `{"Unauthorized":{"message":"Sign in."}}`. Error bodies have no `_tag` field. `endpoint_errors!` declares each endpoint's domain errors. `CommonError` contains the shared errors:

| Error              | Status |
| ------------------ | ------ |
| Unauthorized       | 401    |
| Forbidden          | 403    |
| NotFound           | 404    |
| BadInput           | 400    |
| TooManyRequests    | 429    |
| ServiceUnavailable | 503    |

`Failure<D>::decode` requires one external variant with a matching status and body. Unknown variants, undeclared errors, and malformed bodies remain decoding failures.

`Endpoint` owns the method, path, request types, response type, declared errors, and success status. `GetGreeting` succeeds with 200.

Every contract handler returns `Reply<E>`. The reply adapter selects statuses and serializes bodies. Authentication and request extractors return typed common errors.

`EndpointRoutes::endpoint` rejects raw responses and replies for another endpoint. Compile-fail examples prove both restrictions. The Supabase email hook keeps its external protocol.

The ast-grep rule rejects raw response return types outside the adapters. `moon run :policy` runs this rule.

## Development faults

Only the `development` and `test` environments register `POST /_dev/faults` and its middleware. Other environments register neither.

The request body contains `path` and `error`. The error is a common error name. The next request to that path consumes the fault.

A different path does not consume it. Each application instance owns its fault state. Development faults are not a production administration interface.

With the development stack active, arm one fault:

```sh
proto run moon -- run api:fault -- /api/greeting ServiceUnavailable
```

## Core regions and shells

`RequestFailure<D>` distinguishes declared, common, transport, and decoding failures. The conversion preserves each common case and server message.

`RequestError` contains `SignedOut`, `NotFound`, `Denied`, `BadInput`, `RateLimited`, `Unavailable`, `Offline`, and `InvalidReply`. Each case contains `ViewError`. Server messages remain separate from display copy.

The contract enums and bodies cross JSON and the binary bridge directly. The optional contract `facet` feature adds reflection derives. Only core enables it.

Every reflected contract type has a unique Rust name. `endpoint_errors!(NotesUpdateError as UpdateError { ... })` declares the unique enum and a local alias. No namespace or twin type is needed.

Each failure set has a concrete failure and submission type. Failures contain `Common(RequestError)` or `Declared { error: XError, view: ViewError }`. A per-call core closure supplies `view`. Shells select handling but never format declared error copy.

Regions contain `Loading`, `Failed(failure)`, and `Ready { data, refresh }`. A failed refresh retains ready data unless absence, denial, or sign-out requires removal.

Each submission contains `Idle`, `Pending`, and `Failed(failure)`. Its concrete failure type preserves the endpoint's declared errors.

`ViewError` contains a title, optional description, and typed recovery actions. Shared shell renderers match common cases exhaustively. Feature screens match declared cases.

`SignedOut` starts sign-out through core recovery. Missing items use a generic screen. Domain failures use feature-specific UI.

The core logs each failed endpoint and its cause through `log`. Web, iOS, and Android initialize platform backends. No diagnostics effect is required.

### Read-region discovery and companions

Rust owns `RegionRendering`: `Loading`, `CommonFailure(RequestError)`, `DeclaredFailure`, `Ready { refresh: Refresh }`, and `NotApplicable`.

The projection describes rendering, not the region's data. Common failures and refresh values pass through unchanged. Declared failures select a marker, not replacement error copy.

Codegen discovers reads by shape in the reflected registry. It validates the canonical `RequestError`, `ViewError`, `Refresh`, and `RegionRendering` types and their namespaces.

`RequestError` cases have named `view: ViewError` fields. Cases with server messages also have named `message: String` fields. Discovery preserves this distinction.

A read contains `Loading`, `Failed`, and `Ready { data, refresh }`, with an optional `NotApplicable` case. Discovery rejects malformed candidates instead of silently omitting them.

Submissions, recovery addresses, and `RegionRendering` are not reads. The base sample contains `GreetingRegion`.

The generator writes two companions inside the existing output roots:

| Language | Companion                                                    |
| -------- | ------------------------------------------------------------ |
| Swift    | `apps/ios/Generated/types/app/Sources/App/ReadRegions.swift` |
| Kotlin   | `apps/android/generated/core/codegen/app/ReadRegions.kt`     |

Swift and Kotlin expose `regionRendering` properties on concrete read types. The Dioxus web shell is Rust. It uses the core's own read types and needs no companion.

The Swift package directory remains `app`; its module directory remains `App`. Companions reference the original generated payloads, failures, and refresh values. They do not create payload copies.

Shells and codegen do not maintain separate lists of error variants.

The shape test rejects raw error strings and busy booleans. The core and all three shells change together, without a compatibility layer.

A session change invalidates previous requests. `SignIn` recovery immediately removes local credentials and private views, then requests SDK cleanup.

`SignOut` recovery dispatches the existing sign-out event. The same owner clears local state and requests the Auth sign-out operation.

Each greeting permits one active request. Note navigation invalidates old responses. `LoadLatest` replaces the stored revision but keeps the edit draft.

## Consequences

Handler signatures and endpoint declarations change together. Client code must decode failures through the endpoint contract.

API tests exercise real routes with Postgres and optional OpenFGA. They also cover typed authentication errors and one-shot faults.

`core:clippy-codegen` and `core:test-codegen` check the generator with its `codegen` feature and binary enabled. Tests cover production discovery, canonical validation, rejected candidates, namespaces, and companion emission.

Synthetic generator types cover declared failures, inactive reads, and scalar, list, and set payloads. They do not add artificial production regions.

`android:test` and `ios:test` exercise real `CoreFfi` bindings with generated event serialization, effect decoding, and view decoding. Tests supply responses directly, without Auth services, HTTP servers, or shell UI.

The tests cover loading, separate server messages and display copy, retry success, retained data during failed refresh, denial, and sign-out recovery.

Web tests use the generated Node bindings. Android tests use host JNI. Hostless iOS tests use the owned simulator lifecycle and separate unit-test output paths.

These binding tests are distinct from UI and E2E tests. The sample has no production declared-failure or inactive read; synthetic generator coverage does not prove those shapes through native bindings.

A new endpoint uses the contract request builder. A new read region uses `region!` and `settle`. Shells do not classify HTTP failures.
