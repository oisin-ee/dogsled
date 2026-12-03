//! Frozen client frame bytes. Each test compares `serde_json::to_vec` with literal bytes.

use dogsled_contract::live::ClientFrame;

fn parse(text: &str) -> Result<ClientFrame, serde_json::Error> {
    serde_json::from_str(text)
}

#[test]
fn old_open_frame_keeps_its_bytes() -> Result<(), serde_json::Error> {
    let frame = parse(r#"{"type":"open","id":1,"address":null}"#)?;
    assert_eq!(
        serde_json::to_vec(&frame)?,
        br#"{"type":"open","id":1,"address":null,"conversation":null}"#,
        "an old open frame serializes as before"
    );
    Ok(())
}

#[test]
fn authenticate_frame_round_trips() -> Result<(), serde_json::Error> {
    let bytes = br#"{"type":"authenticate","token":"t"}"#;
    let frame: ClientFrame = serde_json::from_slice(bytes)?;
    assert!(
        matches!(&frame, ClientFrame::Authenticate { token } if token == "t"),
        "the frame is an authenticate frame with its token"
    );
    assert_eq!(
        serde_json::to_vec(&frame)?,
        bytes,
        "the authenticate frame serializes to the same bytes"
    );
    Ok(())
}

#[test]
fn malformed_client_frames_are_rejected() {
    for text in [
        r#"{"type":"authenticate"}"#,
        r#"{"type":"authenticate","token":"t","extra":1}"#,
        r#"{"type":"unknown","token":"t"}"#,
    ] {
        assert!(parse(text).is_err(), "{text} is rejected");
    }
}

#[test]
fn authenticate_debug_hides_the_token() {
    let frame = ClientFrame::Authenticate {
        token: "secret-token-value".to_owned(),
    };
    let debug = format!("{frame:?}");
    assert!(
        !debug.contains("secret-token-value"),
        "the debug output {debug} hides the token"
    );
}
