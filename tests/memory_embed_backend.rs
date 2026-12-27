use rhebok::contexts::memory::write_requests::{save, SaveRequest};
use rhebok::shared::domain::config::Config;

fn lesson(id: Option<&str>, text: &str) -> SaveRequest {
    SaveRequest {
        id: id.map(str::to_string),
        kind: "lesson".into(),
        text: text.into(),
        scope: "global".into(),
        confidence: None,
    }
}

#[test]
fn saving_and_editing_embed_through_the_configured_backend() {
    let data = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("RHEBOK_DB", data.path().join("db")) };

    let mut cfg = Config::default();
    cfg.embed.dimensions = 4;
    let broken = "the remote embedding endpoint is misconfigured";
    cfg.embed.remote_error = Some(broken.into());

    let saved = save(&cfg, lesson(None, "Never comment code unless asked."));
    let edited = save(
        &cfg,
        lesson(Some("0"), "Never comment code unless asked to."),
    );

    for (write, result) in [
        ("remember", saved.map(|_| ())),
        ("edit", edited.map(|_| ())),
    ] {
        let err = result.expect_err(write);
        assert!(
            format!("{err:?}").contains(broken),
            "{write} must build its embedder from the configured backend, which refuses here; got: {err:?}"
        );
    }
    assert!(
        !data.path().join("memory").exists(),
        "a refused write must not create a memory store"
    );
}
