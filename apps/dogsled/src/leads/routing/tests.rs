use std::fs;

use super::*;
use crate::launch_files::{self, Inputs};
use crate::ledger::Ledger;

#[test]
fn image_opening_requires_verified_files_on_the_execution_host() {
    let source = Ledger::temporary();
    let receiver = Ledger::temporary();
    let shell = crate::shell::System::default();
    let context = LaunchContext {
        ledger: &receiver,
        shell: &shell,
        home: receiver.dir.to_str().unwrap(),
        herdr: None,
    };
    let id = crate::leads::new_id();
    let text = "  compare these images  \n";
    let mut delivery = Delivery {
        version: 1,
        id: id.clone(),
        repo: "owner/repo".into(),
        prompt: text.into(),
        attachments: Vec::new(),
        model: None,
        thinking: None,
        validity: crate::jobs::Validity::new(crate::ledger::now_ms()),
        host: "peer".into(),
        requested_host: None,
        route: None,
    };
    assert_eq!(opening(&receiver, &delivery).unwrap(), text);

    let uploads = source.dir.join("uploads");
    fs::create_dir_all(&uploads).unwrap();
    let png: &[u8] = include_bytes!("../../../../../plans/portal-connection-status/meters.png");
    let paths = [uploads.join("z.png"), uploads.join("a.png")];
    for path in &paths {
        fs::write(path, png).unwrap();
    }
    delivery.attachments = vec!["z.png".into(), "a.png".into(), "z.png".into()];
    Inputs::read(&paths)
        .unwrap()
        .store_lead_images(&source, &id)
        .unwrap();
    fs::remove_dir_all(uploads).unwrap();
    assert!(opening(&source, &delivery).unwrap().contains(&format!(
        "\n- {}/z.png",
        launch_files::path(&launch_files::lead_images(&source), &id).display(),
    )));

    let failure = receive(&context, &delivery).unwrap_err();
    assert!(!failure.uncertain);
    assert!(failure.error.to_string().contains("missing launch files"));
    assert!(
        crate::jobs::request_validity(&receiver, &id)
            .unwrap()
            .is_none()
    );

    let envelope = launch_files::envelope(&launch_files::lead_images(&source), &id)
        .unwrap()
        .unwrap();
    let ack = launch_files::receive(&receiver, &id, &envelope).unwrap();
    assert_eq!(
        serde_json::to_value(ack).unwrap(),
        serde_json::json!({"request": id})
    );
    let dest = launch_files::path(&launch_files::lead_images(&receiver), &id);
    let expected = format!(
        "\n\nReference images:\n- {dir}/z.png\n- {dir}/a.png\n- {dir}/z.png",
        dir = dest.display(),
    );
    assert_eq!(
        opening(&receiver, &delivery).unwrap(),
        format!("{text}{expected}")
    );
    delivery.prompt.clear();
    assert_eq!(opening(&receiver, &delivery).unwrap(), expected);
    for name in ["z.png", "a.png"] {
        assert_eq!(fs::read(dest.join(name)).unwrap(), png);
    }

    fs::write(dest.join("z.png"), vec![0; png.len()]).unwrap();
    for failure in [
        receive(&context, &delivery).unwrap_err(),
        deliver(&context, &delivery).unwrap_err(),
    ] {
        assert!(!failure.uncertain);
        assert!(
            failure
                .error
                .to_string()
                .contains("launch file z.png changed")
        );
        assert!(failure.pane.is_none());
    }
    assert!(crate::lead_store::list(&receiver).unwrap().is_empty());
    let now = crate::ledger::now_ms();
    super::super::images::expire(&receiver, now).unwrap();
    assert!(dest.is_dir());
    // No lead owns this transfer after the receiving host rejected it.
    super::super::images::expire(&receiver, now + crate::jobs::RECORD_KEEP_MS + 10_000).unwrap();
    assert!(!dest.exists());
}
