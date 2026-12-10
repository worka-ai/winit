//! UIKit scene lifecycle.
//!
//! iOS 27 stops an app built with its SDK that hasn't adopted UIKit's scene
//! lifecycle (`UIApplicationEvaluateRuntimeIssueForNoSceneLifecycleAdoption`
//! traps at launch), so every winit app crashed there. An app adopts it by
//! declaring a scene in its Info.plist (`UIApplicationSceneManifest`). Then a `UIWindow` is only shown if it
//! belongs to the app's window scene, the one whose session role is
//! `UIWindowSceneSessionRoleApplication`. winit makes its windows with
//! `initWithFrame:`, and UIKit puts those on an internal screen-based scene
//! (`_UIScreenBasedSceneSession`) that never reaches the display: the app
//! ran, but the screen stayed black (seen on the iOS 27.2 simulator).
//!
//! So this module moves winit's windows onto the app's window scene: when
//! that scene connects (`UISceneWillConnectNotification`, which can come
//! before or after the window is made), and before any later window is
//! shown. Apps without a scene in their Info.plist behave as before: no
//! application-role scene ever connects, and nothing here moves a window.

use std::cell::RefCell;

use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, msg_send_id};
use objc2_foundation::{MainThreadMarker, NSArray, NSString};
use objc2_ui_kit::UIApplication;

use super::window::WinitUIWindow;

thread_local! {
    /// Every window winit has made, so a scene that connects later can
    /// take them all. Main thread only, like the windows themselves.
    static WINDOWS: RefCell<Vec<Weak<WinitUIWindow>>> = const { RefCell::new(Vec::new()) };
}

/// Remember a window winit just made.
pub(crate) fn remember(window: &Retained<WinitUIWindow>) {
    WINDOWS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|weak| weak.load().is_some());
        w.push(Weak::from_retained(window));
    });
}

/// Whether `scene` is the app's own window scene (not UIKit's internal
/// screen-based one, and not, say, an external-display scene).
fn is_app_window_scene(scene: &AnyObject) -> bool {
    let is_window_scene: bool = unsafe { msg_send![scene, isKindOfClass: class!(UIWindowScene)] };
    if !is_window_scene {
        return false;
    }
    let session: Option<Retained<AnyObject>> = unsafe { msg_send_id![scene, session] };
    let Some(session) = session else { return false };
    let role: Option<Retained<NSString>> = unsafe { msg_send_id![&session, role] };
    role.is_some_and(|r| r.to_string() == "UIWindowSceneSessionRoleApplication")
}

/// The app's connected window scene, if it has connected yet.
fn app_window_scene(mtm: MainThreadMarker) -> Option<Retained<AnyObject>> {
    let app = UIApplication::sharedApplication(mtm);
    let scenes: Option<Retained<AnyObject>> = unsafe { msg_send_id![&app, connectedScenes] };
    let all: Retained<NSArray<AnyObject>> = unsafe { msg_send_id![&scenes?, allObjects] };
    let scene = all.iter().find(|s| is_app_window_scene(s))?;
    // SAFETY: a live object from the array; retaining it keeps it alive.
    unsafe { Retained::retain(scene as *const AnyObject as *mut AnyObject) }
}

/// Put `window` on `scene` unless it's already there.
fn move_to(window: &WinitUIWindow, scene: &AnyObject) {
    let current: *mut AnyObject = unsafe { msg_send![window, windowScene] };
    if !std::ptr::eq(current, scene) {
        let _: () = unsafe { msg_send![window, setWindowScene: scene] };
    }
}

/// Before a window is shown: put it on the app's window scene, if that has
/// connected.
pub(crate) fn attach(mtm: MainThreadMarker, window: &WinitUIWindow) {
    if let Some(scene) = app_window_scene(mtm) {
        move_to(window, &scene);
    }
}

/// A scene is connecting (`UISceneWillConnectNotification`; its object is
/// the scene). If it's the app's window scene, move every window winit has
/// made onto it and show them.
pub(crate) fn scene_will_connect(scene: &AnyObject) {
    if !is_app_window_scene(scene) {
        return;
    }
    let windows: Vec<Retained<WinitUIWindow>> =
        WINDOWS.with(|w| w.borrow().iter().filter_map(|weak| weak.load()).collect());
    for window in windows {
        move_to(&window, scene);
        window.makeKeyAndVisible();
    }
}
