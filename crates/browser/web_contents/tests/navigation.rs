//! Stable Page handles and joint navigation history, exercised without a shell.
use navigation_history::FrameLoadType;
use std::sync::Arc;
use web_contents::{
    HistoryNavigation, NavigationController, PageStatus, SessionStorageNamespace, WebContents,
};

#[test]
fn child_commits_keep_distinct_joint_entries_with_one_root_frame_item() {
    let frame = |url: &str| {
        let item = navigation_history::HistoryItemOwner::Create();
        item.SetURL(url.into());
        item.Snapshot()
    };
    let mut first = frame("https://root.test/");
    Arc::make_mut(&mut first).children = vec![navigation_history::ChildHistoryItemSnapshot {
        unique_name: "child".into(),
        item: frame("https://child.test/first"),
    }]
    .into();
    let storage = SessionStorageNamespace::new();
    let mut tab: WebContents<_> = WebContents::new(
        Some(()),
        PageStatus::default(),
        NavigationController::default(),
        storage.clone(),
    );
    assert!(Arc::ptr_eq(tab.session_storage(), &storage));
    tab.commit_history(first, FrameLoadType::Standard);
    let first = tab.history()[0].clone();
    let mut second = first.clone();
    Arc::make_mut(&mut second).children = vec![navigation_history::ChildHistoryItemSnapshot {
        unique_name: "child".into(),
        item: frame("https://child.test/second"),
    }]
    .into();
    tab.commit_child_history(second, FrameLoadType::Standard);
    let second = tab.history()[1].clone();
    assert_eq!(first.item_sequence_number, second.item_sequence_number);
    assert_ne!(first.session_entry_id, second.session_entry_id);
    assert_eq!((tab.history_index(), tab.history().len()), (1, 2));

    let Some(HistoryNavigation::Traverse(entry)) = tab.go_to_offset(-1) else {
        panic!("a subframe traversal should reuse the root document");
    };
    assert_eq!(entry.item.session_entry_id, first.session_entry_id);
    assert_eq!((entry.state.offset, entry.state.length), (0, 2));

    let mut request = loader::network::URLRequest::default();
    tab.prepare_request(&mut request, FrameLoadType::BackForward);
    request.navigation.as_mut().unwrap().history_item = Some(first.clone());
    tab.prepare_request(&mut request, FrameLoadType::BackForward);
    assert!(request.navigation.as_ref().unwrap().back_entries.is_empty());
    assert_eq!(
        request.navigation.as_ref().unwrap().forward_entries[0].session_entry_id,
        second.session_entry_id
    );
    let generation = tab.begin_navigation(&request, request.url.clone(), String::new());
    assert_eq!(tab.current_history_index(), 0);
    tab.discard_pending_navigation(generation);

    tab.commit_child_history(first.clone(), FrameLoadType::BackForward);
    assert_eq!(tab.history_index(), 0);
    tab.commit_child_history(first.clone(), FrameLoadType::ReplaceCurrentItem);
    assert_eq!((tab.history_index(), tab.history().len()), (0, 2));
    assert_eq!(tab.history()[0].session_entry_id, first.session_entry_id);
    tab.commit_child_history(second, FrameLoadType::BackForward);
    assert_eq!(tab.history_index(), 1);
    tab.commit_child_history(first.clone(), FrameLoadType::BackForward);
    let mut replacement = first.clone();
    Arc::make_mut(&mut replacement).children = vec![navigation_history::ChildHistoryItemSnapshot {
        unique_name: "child".into(),
        item: frame("https://child.test/new"),
    }]
    .into();
    tab.commit_child_history(replacement, FrameLoadType::Standard);
    assert_eq!((tab.history_index(), tab.history().len()), (1, 2));
    assert_eq!(
        tab.history()[0].children[0].item.url,
        "https://child.test/first"
    );
    assert_eq!(
        tab.history()[1].children[0].item.url,
        "https://child.test/new"
    );
}
#[test]
fn committed_snapshots_preserve_identity_across_navigation_and_traversal() {
    let snapshot = |url: &str| {
        let owner = navigation_history::HistoryItemOwner::Create();
        owner.SetURL(url.into());
        owner.Snapshot()
    };
    let first = snapshot("https://first.test");
    let second = snapshot("https://second.test");
    let mut tab: WebContents<_> = WebContents::new(
        Some(Box::new(String::from("third committed document"))),
        PageStatus::default(),
        NavigationController::default(),
        SessionStorageNamespace::new(),
    );
    tab.commit_history(first.clone(), FrameLoadType::Standard);
    let first = tab.history()[0].clone();
    tab.commit_history(second.clone(), FrameLoadType::Standard);
    let second = tab.history()[1].clone();

    let mut request = loader::network::URLRequest::default();
    tab.prepare_request(&mut request, FrameLoadType::Standard);
    let metadata = request.navigation.as_ref().unwrap();
    assert!(Arc::ptr_eq(&metadata.back_entries[0], &first));
    assert!(Arc::ptr_eq(&metadata.back_entries[1], &second));
    assert!(metadata.forward_entries.is_empty());

    let Some(HistoryNavigation::Load {
        request: traversal, ..
    }) = tab.go_to_offset(-1)
    else {
        panic!("an unrelated document requires a new load");
    };
    assert_eq!(traversal.url, first.url);
    let metadata = traversal.navigation.as_ref().unwrap();
    assert!(metadata.back_entries.is_empty());
    assert!(Arc::ptr_eq(&metadata.forward_entries[0], &second));
    tab.commit_history(first.clone(), FrameLoadType::BackForward);
    assert_eq!(tab.history_index(), 0);

    let replacement = navigation_history::HistoryItemOwner::Restore(&first);
    replacement.SetURL("https://first.test#replacement".into());
    let replacement = replacement.Snapshot();
    tab.commit_history(replacement.clone(), FrameLoadType::ReplaceCurrentItem);
    let replacement = tab.history()[0].clone();
    assert_eq!(first.url, "https://first.test");
    assert!(Arc::ptr_eq(&tab.history()[0], &replacement));
    assert_eq!(tab.history().len(), 2);

    let third = snapshot("https://third.test");
    tab.commit_history(third.clone(), FrameLoadType::Standard);
    let third = tab.history()[1].clone();
    assert_eq!(tab.history().len(), 2);
    assert!(Arc::ptr_eq(&tab.history()[1], &third));
    let HistoryNavigation::Load {
        request: mut reload,
        ..
    } = tab.reload()
    else {
        panic!("reload requires a new load");
    };
    let metadata = reload.navigation.as_ref().unwrap();
    assert!(Arc::ptr_eq(metadata.history_item.as_ref().unwrap(), &third));
    assert!(Arc::ptr_eq(&metadata.back_entries[0], &replacement));
    assert!(metadata.forward_entries.is_empty());

    let refreshed = navigation_history::HistoryItemOwner::Restore(&third);
    refreshed.SetDocumentState(vec![std::rc::Rc::<[u16]>::from([65u16])]);
    let refreshed = refreshed.Snapshot();
    tab.update_history_state(refreshed.clone());
    let refreshed = tab.history()[1].clone();
    assert_eq!(tab.history_index(), 1);
    assert_eq!(tab.history().len(), 2);
    tab.prepare_request(&mut reload, FrameLoadType::Reload);
    assert!(Arc::ptr_eq(
        reload
            .navigation
            .as_ref()
            .unwrap()
            .history_item
            .as_ref()
            .unwrap(),
        &refreshed,
    ));

    let committed_identity = tab.primary_page().unwrap().as_ref() as *const String;
    tab.status.location = third.url.clone();
    tab.status.title = "Third document".into();
    let mut new_navigation = loader::network::URLRequest {
        url: "https://slow.test".into(),
        ..Default::default()
    };
    tab.prepare_request(&mut new_navigation, FrameLoadType::Standard);
    let generation =
        tab.begin_navigation(&new_navigation, new_navigation.url.clone(), String::new());
    assert_eq!(generation, 1);
    tab.attach_pending_page(generation, Box::new("uncommitted new document".into()))
        .unwrap();
    assert_eq!(tab.history().len(), 2);
    assert_eq!(tab.current_history_index(), 1);
    assert_eq!(tab.history_index_for_offset(-1), Some(0));
    assert_eq!(tab.history_index_for_offset(1), None);

    // Replacing a pending new URL with Back uses an existing entry index,
    // while retaining the original committed Page for cancellation.
    let generation = tab.begin_navigation(&traversal, traversal.url.clone(), String::new());
    assert_eq!(generation, 2);
    // An outgoing producer can arrive after the next request. Neither
    // attaching it nor a premature commit may consume the new slot.
    assert!(tab
        .attach_pending_page(1, Box::new("stale".into()))
        .is_err());
    assert!(tab.commit_pending_navigation(generation).is_none());
    assert_eq!(tab.pending_generation(), Some(generation));
    tab.attach_pending_page(
        generation,
        Box::new("uncommitted traversal document".into()),
    )
    .unwrap();
    tab.update_history_state(refreshed);
    assert_eq!(tab.pending_generation(), Some(2));
    assert_eq!(tab.history_index(), 1);
    assert_eq!(tab.current_history_index(), 0);
    assert_eq!(tab.history_index_for_offset(-1), None);
    assert_eq!(tab.history_index_for_offset(1), Some(1));
    assert!(matches!(
        tab.go_to_offset(1),
        Some(HistoryNavigation::CancelPending)
    ));
    let HistoryNavigation::Load {
        request,
        cancel_pending,
    } = tab.reload()
    else {
        panic!("reload during traversal should select the committed entry");
    };
    assert!(cancel_pending);
    assert_eq!(request.url, third.url);
    assert!(!tab.discard_pending_navigation(1));
    assert!(tab.commit_pending_navigation(1).is_none());
    assert_eq!(
        tab.primary_page().unwrap().as_ref() as *const String,
        committed_identity
    );
    assert!(tab.discard_pending_navigation(2));
    assert_eq!(tab.status.location, third.url);
    assert_eq!(tab.status.title, "Third document");
    assert!(!tab.status.loading);
    assert_eq!(tab.current_history_index(), 1);
    assert_eq!(tab.document_generation(), 2);
    assert_eq!(
        tab.primary_page().unwrap().as_ref() as *const String,
        committed_identity
    );
    assert_eq!(tab.history().len(), 2);

    let generation = tab.begin_navigation(&traversal, traversal.url.clone(), String::new());
    assert_eq!(generation, 3);
    tab.attach_pending_page(generation, Box::new("first committed document".into()))
        .unwrap();
    let previous = tab.commit_pending_navigation(3).unwrap();
    assert_eq!(previous.as_ref() as *const String, committed_identity);
    tab.commit_history(replacement, FrameLoadType::BackForward);
    assert_eq!(tab.history_index(), 0);
    assert_eq!(tab.history().len(), 2);
    assert!(tab.pending_generation().is_none());
}

#[test]
fn navigation_preparation_is_one_shot_and_follows_the_committed_page() {
    let mut tab: WebContents<_, (), _> = WebContents::new(
        Some("primary"),
        PageStatus::default(),
        NavigationController::default(),
        SessionStorageNamespace::new(),
    );
    let request = || loader::network::URLRequest::default();
    let first = tab.prepare_navigation(7, request(), "first");
    let latest = tab.prepare_navigation(7, request(), "latest");
    assert!(tab.resume_navigation(7, Some(first)).is_none());
    assert_eq!(tab.retarget_preparation(7), None);
    assert_eq!(tab.retarget_preparation(8), Some(latest));
    assert!(tab.resume_navigation(7, None).is_none());
    assert!(tab.resume_navigation(7, Some(latest)).is_none());
    assert_eq!(tab.resume_navigation(8, Some(latest)).unwrap().1, "latest");
    assert!(tab.resume_navigation(8, Some(latest)).is_none());

    let cancelled = tab.prepare_navigation(8, request(), "cancel");
    assert!(tab.cancel_preparation());
    assert!(tab.resume_navigation(8, Some(cancelled)).is_none());
    tab.prepare_navigation(8, request(), "failed page");
    assert_eq!(tab.resume_navigation(8, None).unwrap().1, "failed page");
}

#[test]
fn deferred_request_lives_only_as_long_as_its_page_reservation() {
    let mut tab: WebContents<_> = WebContents::new(
        Some(11),
        PageStatus::default(),
        NavigationController::default(),
        SessionStorageNamespace::new(),
    );
    let request = loader::network::URLRequest::default();
    let first = tab.begin_navigation(&request, "first".into(), String::new());
    assert!(tab.defer_pending_request(first, request.clone()).is_ok());
    let second = tab.begin_navigation(&request, "second".into(), String::new());
    assert!(tab.take_pending_request().is_none());
    assert!(tab.defer_pending_request(first, request.clone()).is_err());
    assert!(tab.defer_pending_request(second, request.clone()).is_ok());
    assert_eq!(tab.take_pending_request().unwrap().0, second);
    assert!(tab.take_pending_request().is_none());
    tab.attach_pending_page(second, 12).unwrap();
    assert!(tab.defer_pending_request(second, request.clone()).is_err());
    assert_eq!(tab.commit_pending_navigation(second), Some(11));

    let third = tab.begin_navigation(&request, "third".into(), String::new());
    assert!(tab.defer_pending_request(third, request).is_ok());
    assert!(tab.discard_pending_navigation(third));
    assert!(tab.take_pending_request().is_none());
    assert_eq!(tab.primary_page(), Some(&12));
}

#[test]
fn outgoing_metadata_survives_cancel_without_overwriting_the_pending_address() {
    use web_contents::StatusChange;
    let mut tab: WebContents<_> = WebContents::new(
        Some(0),
        PageStatus {
            location: "about:home".into(),
            title: "New tab".into(),
            ..Default::default()
        },
        NavigationController::default(),
        SessionStorageNamespace::new(),
    );
    assert_eq!(
        tab.update_primary_status("data:text/html,home".into(), "Internal".into(), false),
        StatusChange::Updated
    );
    assert_eq!(tab.status.location, "about:home");
    assert_eq!(tab.status.title, "New tab");
    tab.status.location = "https://example.test/".into();
    assert_eq!(
        tab.update_primary_status("https://example.test/a".into(), "A".into(), true),
        StatusChange::LocationChanged
    );
    assert_eq!(tab.update_load_progress(35).unwrap().load_progress, 35);
    assert_eq!(tab.update_load_progress(25).unwrap().load_progress, 35);

    let request = loader::network::URLRequest::default();
    let generation = tab.begin_navigation(&request, "https://new.test/".into(), "New".into());
    assert_eq!(
        tab.update_primary_status("https://example.test/b".into(), "B".into(), false),
        StatusChange::Outgoing
    );
    assert!(tab.update_load_progress(100).is_none());
    assert_eq!(tab.status.location, "https://new.test/");
    assert!(tab.status.loading);
    assert_eq!(tab.status.title, "New");
    assert_eq!(tab.status.load_progress, 10);
    assert!(tab.discard_pending_navigation(generation));
    assert_eq!(tab.status.location, "https://example.test/b");
    assert_eq!(tab.status.title, "B");
    assert_eq!(tab.status.load_progress, 100);
    assert!(!tab.status.loading);
}

#[test]
fn reload_uses_the_visible_address_before_commit_and_keeps_internal_urls() {
    let mut contents: WebContents<()> = WebContents::new(
        None,
        PageStatus::default(),
        NavigationController::default(),
        SessionStorageNamespace::new(),
    );
    let html = "data:text/html,new-tab";
    let request = loader::network::URLRequest {
        url: html.into(),
        ..Default::default()
    };
    let generation = contents.begin_navigation(&request, "about:home".into(), "New tab".into());
    let HistoryNavigation::Load {
        request,
        cancel_pending,
    } = contents.reload()
    else {
        panic!("initial reload needs a producer");
    };
    assert_eq!(request.url, "about:home");
    assert!(!cancel_pending);
    contents.attach_pending_page(generation, ()).unwrap();
    contents.commit_pending_navigation(generation);
    let item = navigation_history::HistoryItemOwner::Create();
    item.SetURL(html.into());
    contents.commit_history(item.Snapshot(), FrameLoadType::Standard);
    let HistoryNavigation::Load {
        request,
        cancel_pending,
    } = contents.reload()
    else {
        panic!("committed reload needs a producer");
    };
    assert!(cancel_pending);
    assert_eq!(request.url, "about:home");
    assert_eq!(contents.history()[0].url, html);
}
