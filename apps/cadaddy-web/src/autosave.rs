//! Autosave in the browser: the engine's store autosave ([`cadaddy_engine::autosave::store`])
//! kept in the page's local storage. Drawings a closed, crashed or reloaded tab left unsaved are
//! offered back by Drawing Recovery on the next visit: at once, because a tab lets go of its
//! autosaves when its page is hidden, and a reloaded tab (which keeps its session storage) names
//! the instance it replaces even when that one crashed with no chance to let go.

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::js_sys;

/// The session-storage key of this tab's autosave instance id (kept across reloads of the tab).
const INSTANCE_KEY: &str = "cadaddy.autosave.instance";

fn local() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn get(key: &str) -> Option<String> {
    local()?.get_item(key).ok().flatten()
}

/// `false` when the browser refuses (storage full or blocked).
fn set(key: &str, value: &str) -> bool {
    local().is_some_and(|s| s.set_item(key, value).is_ok())
}

fn remove(key: &str) {
    if let Some(s) = local() {
        let _ = s.remove_item(key);
    }
}

fn keys() -> Vec<String> {
    let Some(s) = local() else { return Vec::new() };
    let n = s.length().unwrap_or(0).min(10_000);
    (0..n).filter_map(|i| s.key(i).ok().flatten()).collect()
}

fn now() -> f64 {
    js_sys::Date::now() / 1000.0
}

fn session() -> Option<web_sys::Storage> {
    web_sys::window()?.session_storage().ok().flatten()
}

/// Release the tab's lock whenever its page is hidden (closed, reloaded, navigated away), and
/// hold it again when the page comes back from the back/forward cache.
fn listen_page(instance: &str) {
    let Some(window) = web_sys::window() else { return };
    let id = instance.to_string();
    let on_hide = Closure::<dyn FnMut()>::new(move || cadaddy_engine::autosave::store::release_lock(&id));
    if window.add_event_listener_with_callback("pagehide", on_hide.as_ref().unchecked_ref()).is_ok() {
        // The listener lives as long as the page.
        on_hide.forget();
    }
    let id = instance.to_string();
    let on_show = Closure::<dyn FnMut(web_sys::PageTransitionEvent)>::new(move |e: web_sys::PageTransitionEvent| {
        if e.persisted() {
            cadaddy_engine::autosave::store::hold_lock(&id);
        }
    });
    if window.add_event_listener_with_callback("pageshow", on_show.as_ref().unchecked_ref()).is_ok() {
        on_show.forget();
    }
}

/// Install browser storage as the autosave store and turn autosave on for `app`.
pub fn enable(app: &mut cadaddy_ui_egui::CadApp) {
    if local().is_none() {
        log::warn!("autosave: the browser's local storage is not available");
        return;
    }
    cadaddy_engine::autosave::store::set_store(cadaddy_engine::autosave::store::Store { get, set, remove, keys, now });
    let random = (js_sys::Math::random() * 1e9) as u32;
    // A reloaded tab: the instance it ran before has stopped, its autosaves are offered now.
    let previous = session().and_then(|s| s.get_item(INSTANCE_KEY).ok().flatten());
    let instance = cadaddy_engine::autosave::store::start_instance(previous.as_deref(), random, now());
    if let Some(s) = session() {
        let _ = s.set_item(INSTANCE_KEY, &instance);
    }
    listen_page(&instance);
    app.enable_store_autosave(instance);
}
