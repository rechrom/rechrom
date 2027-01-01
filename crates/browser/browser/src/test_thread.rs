//! The source native heap and DEFINE_STATIC_LOCAL caches belong to one browser
//! thread. Keep all native browser regression work on that thread, including
//! when the Rust test harness runs the surrounding tests concurrently.
use std::{
    any::Any,
    sync::{mpsc, OnceLock},
};
use dom::DOMLayoutMutations as _;
type Reply = Result<(), Box<dyn Any + Send>>;
type Request = (fn(), mpsc::Sender<Reply>);
pub(crate) fn run(body: fn()) {
    static THREAD: OnceLock<mpsc::Sender<Request>> = OnceLock::new();
    let sender = THREAD.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<Request>();
        std::thread::Builder::new()
            .name("source-browser-native-tests".into())
            // Native layout and reentrant JavaScript callbacks share this
            // thread. Its fixture runtime has a 4 MiB checked JS stack budget.
            .stack_size(32 * 1024 * 1024)
            .spawn(move || {
                for (body, reply) in receiver {
                    let result = std::panic::catch_unwind(body);
                    let _ = reply.send(result);
                }
            })
            .expect("native browser test thread");
        sender
    });
    let (reply, result) = mpsc::channel();
    sender
        .send((body, reply))
        .expect("native browser test dispatch");
    if let Err(error) = result.recv().expect("native browser test result") {
        std::panic::resume_unwind(error);
    }
}

/// Fixture wiring lives in the consuming host, never in production DOM.
pub(crate) fn BuildDOMProjection(
    owner: &mut dom::DOM,
    interaction: &dom::UserInteractionState,
    engine: &mut layout::LayoutEngine,
) -> *mut layout::testing::LayoutObject {
    owner.EmitLayoutMutations(interaction, |document, mutation| !engine.UpdateTree(document, mutation).is_empty());
    layout::testing::ResidentLayoutTree(engine.Query()).expect("projected tree").Root() as *const _ as *mut _
}

/// The renderer preferences the app host installs before any input
/// (WebViewImpl::UpdateRendererPreferences: Settings::SetEditingBehavior, the
/// UI locale and smart insert/delete), as `apps/rechrom_desktop` and the
/// text_controls fixture do; SelectionController and touch adjustment read
/// them.
pub(crate) fn InstallInteractionTextSettings(page: &mut crate::page::Page) {
    let editing_behavior = if cfg!(target_os = "macos") {
        interaction::embedder::editing::EditingBehaviorType::Mac
    } else if cfg!(target_os = "windows") {
        interaction::embedder::editing::EditingBehaviorType::Windows
    } else if cfg!(target_os = "android") {
        interaction::embedder::editing::EditingBehaviorType::Android
    } else {
        interaction::embedder::editing::EditingBehaviorType::Unix
    };
    page.Apply(crate::page::PageHostInput::InteractionTextSettings {
        editing_behavior,
        ui_locale: c"en-US".to_owned(),
        smart_insert_delete_enabled: cfg!(target_os = "macos"),
    })
    .unwrap();
}

/// Only tests that explicitly use network fixtures opt in to sockets.
pub(crate) fn network_platform() -> platform::ContextOptions {
    platform::ContextOptions {
        http: platform_system::options().http,
        ..Default::default()
    }
}
