use super::*;

#[test]
fn server_connection_preserves_start_error_and_final_concurrent_probe() {
    let local = Endpoint::local(condr_host::default_socket_path());
    let (_, failed) = connect_to_server_with(
        local.clone(),
        || {
            Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid endpoint marker",
            ))
        },
        |_| Err::<(), String>("named pipe was not found".into()),
    );
    assert_eq!(
        failed.unwrap_err(),
        "Failed to start Condr on this device: invalid endpoint marker"
    );

    let (_, concurrent) = connect_to_server_with(
        local,
        || Err(std::io::Error::other("concurrent launcher won")),
        |_| Ok("connected concurrently"),
    );
    assert_eq!(concurrent.unwrap(), "connected concurrently");

    let remote = tcp("127.0.0.1:4242");
    let (connected_endpoint, connected) = connect_to_server_with(
        remote.clone(),
        || panic!("remote endpoints must not start the local server"),
        |_| Ok(()),
    );
    assert_eq!(connected_endpoint, remote);
    connected.unwrap();
}

#[test]
fn condr_assets_include_custom_and_kit_icons() {
    let assets = CondrAssets::new();
    let listed = assets.list("icons/").unwrap();
    // Every agent's mark is drawn from the path its spec names (ADR 0035).
    let marks = condr_core::AgentKind::ALL.map(|kind| format!("icons/{}", kind.spec().mark));
    for path in [
        "icons/circle.svg",
        "icons/circle-filled.svg",
        "icons/server-plus.svg",
        "icons/kilo.svg",
        "icons/qoder.svg",
        "icons/mimo.svg",
        "icons/qwen.svg",
        "icons/info.svg",
        "icons/settings.svg",
        // A menu item's icon outside Kit's default set draws as an empty slot.
        "icons/pencil.svg",
        "icons/git-branch-plus.svg",
        "icons/git-branch-minus.svg",
        "icons/folder-git-2.svg",
        // Open in New Window and Bring Back.
        "icons/square-arrow-up-right.svg",
        "icons/square-arrow-down-left.svg",
        "icons/plug.svg",
        "icons/unplug.svg",
        "icons/trash.svg",
        "icons/download.svg",
        "icons/upload.svg",
        "icons/copy-slash.svg",
        "icons/file-plus.svg",
        "icons/folder-plus.svg",
        "icons/file-text.svg",
        "icons/copy.svg",
        "icons/folder-open.svg",
        "icons/square-terminal.svg",
        "icons/external-link.svg",
        "icons/file-diff.svg",
        "icons/funnel.svg",
    ]
    .into_iter()
    .chain(marks.iter().map(String::as_str))
    {
        let bytes = assets
            .load(path)
            .unwrap()
            .expect("Condr and GPUI Kit icons should be embedded");
        assert!(bytes.starts_with(b"<svg"), "invalid SVG asset: {path}");
        assert!(listed.iter().any(|listed| listed.as_ref() == path));
    }
    // Listing an icon is not embedding it: a path added to the list without its
    // `load` arm draws as an empty button.
    for path in &listed {
        assert!(
            assets.load(path).unwrap().is_some(),
            "listed icon is not embedded: {path}"
        );
    }
    let listed = assets.list("icons/circle").unwrap();
    assert!(
        listed
            .iter()
            .any(|path| path.as_ref() == "icons/circle.svg")
    );
}

#[test]
fn single_instance_lock_admits_one_holder_at_a_time() {
    let directory = std::env::temp_dir().join(format!(
        "condr-instance-lock-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let path = directory.join("condr.lock");

    let held = lock_exclusively(&path).expect("the first GUI takes the lock");
    let refused = lock_exclusively(&path).expect_err("a second GUI must be refused");
    assert_eq!(refused.kind(), std::io::ErrorKind::WouldBlock);

    drop(held);
    lock_exclusively(&path).expect("the lock is free once the first GUI exits");
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn single_instance_lock_lives_in_the_platform_runtime_directory() {
    assert_eq!(
        single_instance_lock_path(),
        condr_core::runtime_directory().map(|root| root.join("condr.lock"))
    );
}
