//! The host supplies a compiled module to each new session worker. Only that
//! worker can dispatch the provider's synchronous engine requests.
use super::{BROWSER, INPUT};
use browser_app::InspectionHost;
use std::cell::RefCell;

type Exchange = Box<dyn FnMut(&[u8]) -> Vec<u8>>;
thread_local! {
    static ENGINE:RefCell<Option<Exchange>>=const {RefCell::new(None)};
}

#[link(wasm_import_module = "rechrom")]
extern "C" {
    fn run_inspection();
}

fn run(engine: Exchange) {
    ENGINE.set(Some(engine));
    // The host re-enters inspection_request only on this worker, and
    // returns on disconnect. No RefCell borrow spans the import.
    unsafe { run_inspection() }
    ENGINE.set(None);
}

#[no_mangle]
pub extern "C" fn inspection_request() -> u64 {
    ENGINE.with_borrow_mut(|engine| {
        let Some(call) = engine else { return 0 };
        INPUT.with_borrow_mut(|input| {
            *input = call(input);
            ((input.len() as u64) << 32) | input.as_ptr() as u64
        })
    })
}

#[no_mangle]
pub extern "C" fn install_devtools() -> bool {
    let Ok(html) = String::from_utf8(INPUT.take()) else {
        return false;
    };
    if html.is_empty() {
        return false;
    }
    BROWSER.with_borrow(|b| {
        b.as_ref().is_some_and(|b| {
            b.app.set_devtools_client(html).is_ok()
                && b.app
                    .set_cdp_backend(Some(|| InspectionHost::new(run)))
                    .is_ok()
        })
    })
}
