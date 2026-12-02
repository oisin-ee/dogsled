// The template's own routes. The gateway's tests need a built `dogsled web`
// and are in tests/gateway.rs, which `moon run api:test-gateway` runs.
include!("common/harness.rs");
include!("common/greeting.rs");
