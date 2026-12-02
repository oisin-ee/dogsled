// The gateway against a real `dogsled web`. `DOGSLED_TEST_BIN` names its
// binary; `moon run api:test-gateway` builds it and sets the variable. A
// test fails, and does not skip, when the variable is missing.
include!("common/harness.rs");
include!("common/dogsled.rs");
include!("common/recorder.rs");
include!("common/gateway.rs");
