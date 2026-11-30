//! The chat process's environment holds no host token and no Nostavio variable, even when the
//! host's own environment does. One test in its own binary: it changes this process's
//! environment before any chat runs.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

mod chat_support;

use chat_support::*;

#[tokio::test]
#[allow(unsafe_code)] // set_var: this binary's only test, before the chat process starts.
async fn the_childs_environment_has_no_host_token() {
    let h = chat_host().await;
    let token = h.host.ctx.token.clone();
    assert!(token.len() >= 32);
    // SAFETY: no other thread reads or writes the environment concurrently in this test binary
    // (one test; the host's tasks do not touch the environment).
    unsafe {
        std::env::set_var("NV_PLANTED_FOR_TEST", "x");
        std::env::set_var("PLANTED_TOKEN_COPY", format!("token={token};"));
    }
    let chat = h.new_chat().await;
    h.send(&chat.id, "plain", "").await;
    let v = h.wait_idle(&chat.id, 1).await;
    assert_eq!(footer(&v).0, nv_core::TurnStatus::Done, "{:?}", footer(&v));
    let run = runs(&h.records()).pop().unwrap();
    let names: Vec<String> = run["envNames"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    assert!(!names.is_empty());
    assert!(
        names.iter().any(|n| n.eq_ignore_ascii_case("PATH")),
        "{names:?}"
    );
    assert!(
        !names.contains(&"NV_PLANTED_FOR_TEST".to_string()),
        "{names:?}"
    );
    assert!(
        !names.contains(&"PLANTED_TOKEN_COPY".to_string()),
        "{names:?}"
    );
    assert!(
        !names
            .iter()
            .any(|n| n.to_ascii_uppercase().starts_with("NV_")),
        "{names:?}"
    );
    // Nor on the command line.
    let args = run["args"].to_string();
    assert!(!args.contains(&token));
    h.shutdown().await;
}
