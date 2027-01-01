//! Keep awake: while the status bar box is ticked, the Mac does not go to
//! sleep and chat apps (Teams, Slack) keep showing the user as online.
//!
//! macOS only for now. On other systems `SUPPORTED` is false and the window
//! hides the box.
//!
//! How it works on macOS: every 30 seconds the worker calls IOKit's
//! `IOPMAssertionDeclareUserActivity`, the call behind `caffeinate -u`. It
//! tells the system the user is active, which resets the idle timer that
//! Teams and Slack read to switch to "away", and keeps the display on. A
//! second assertion, `PreventUserIdleSystemSleep`, keeps the Mac from idle
//! sleep. Unticking the box releases both, so the Mac sleeps again after
//! its own Energy Saver time.
//!
//! Safety net: if the idle timer still grows past a minute while the box is
//! ticked, the worker nudges the cursor one pixel and back, like a mouse
//! move. macOS only lets an app do that once it is allowed under Privacy &
//! Security > Accessibility; without that the nudge does nothing.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Whether this build can keep the computer awake at all.
pub const SUPPORTED: bool = cfg!(target_os = "macos");

/// Start the worker. `on` is read every tick, so flipping it takes effect
/// within a second.
pub fn spawn(on: Arc<AtomicBool>) {
    if !SUPPORTED {
        return;
    }
    std::thread::Builder::new()
        .name("keep-awake".into())
        .spawn(move || run(on))
        .expect("could not start the keep-awake thread");
}

/// How often the user activity is declared again. Well under the idle
/// time after which Teams (about 5 to 10 minutes) or Slack show away.
#[cfg(target_os = "macos")]
const DECLARE_EVERY_SECS: u64 = 30;

/// Idle time, right after a declare, above which the cursor nudge runs.
#[cfg(target_os = "macos")]
const NUDGE_IF_IDLE_SECS: f64 = 60.0;

#[cfg(target_os = "macos")]
fn run(on: Arc<AtomicBool>) {
    let mut held: Option<mac::Held> = None;
    let mut since_declare = DECLARE_EVERY_SECS; // declare at once
    let mut warned_nudge = false;
    loop {
        if on.load(std::sync::atomic::Ordering::SeqCst) {
            let h = held.get_or_insert_with(|| {
                since_declare = DECLARE_EVERY_SECS;
                mac::Held::new()
            });
            if since_declare >= DECLARE_EVERY_SECS {
                since_declare = 0;
                h.declare_activity();
                let idle = mac::idle_seconds();
                if idle > NUDGE_IF_IDLE_SECS {
                    mac::nudge_cursor();
                    if !warned_nudge {
                        warned_nudge = true;
                        eprintln!(
                            "green-chains-app: keep awake: idle timer at {idle:.0}s after declaring \
                             user activity, nudging the cursor instead (needs Accessibility)"
                        );
                    }
                }
            }
        } else {
            // Dropping releases both assertions.
            held = None;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        since_declare += 1;
    }
}

#[cfg(not(target_os = "macos"))]
fn run(_on: Arc<AtomicBool>) {}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CStr, c_void};

    type CFStringRef = *const c_void;
    type CFTypeRef = *const c_void;
    type IOReturn = i32;
    type IOPMAssertionID = u32;

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_IOPM_ASSERTION_LEVEL_ON: u32 = 255;
    const K_IOPM_USER_ACTIVE_LOCAL: u32 = 0;
    const K_IO_RETURN_SUCCESS: IOReturn = 0;
    const K_IOPM_NULL_ASSERTION_ID: IOPMAssertionID = 0;

    const K_CG_EVENT_SOURCE_STATE_HID_SYSTEM: i32 = 1;
    const K_CG_ANY_INPUT_EVENT_TYPE: u32 = !0;
    const K_CG_EVENT_MOUSE_MOVED: u32 = 5;
    const K_CG_MOUSE_BUTTON_LEFT: u32 = 0;
    const K_CG_HID_EVENT_TAP: u32 = 0;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            c_str: *const std::ffi::c_char,
            encoding: u32,
        ) -> CFStringRef;
        fn CFRelease(cf: CFTypeRef);
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(
            assertion_type: CFStringRef,
            level: u32,
            name: CFStringRef,
            id: *mut IOPMAssertionID,
        ) -> IOReturn;
        fn IOPMAssertionDeclareUserActivity(
            name: CFStringRef,
            user_type: u32,
            id: *mut IOPMAssertionID,
        ) -> IOReturn;
        fn IOPMAssertionRelease(id: IOPMAssertionID) -> IOReturn;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
        fn CGEventCreate(source: *const c_void) -> *const c_void;
        fn CGEventGetLocation(event: *const c_void) -> CGPoint;
        fn CGEventCreateMouseEvent(
            source: *const c_void,
            mouse_type: u32,
            at: CGPoint,
            button: u32,
        ) -> *const c_void;
        fn CGEventPost(tap: u32, event: *const c_void);
    }

    /// A CFString that is released when dropped.
    struct CfStr(CFStringRef);

    impl CfStr {
        fn new(s: &CStr) -> Self {
            // SAFETY: s is a valid NUL terminated string; a null allocator
            // means the default one.
            Self(unsafe {
                CFStringCreateWithCString(std::ptr::null(), s.as_ptr(), K_CF_STRING_ENCODING_UTF8)
            })
        }
    }

    impl Drop for CfStr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: we own this reference from the Create call.
                unsafe { CFRelease(self.0) }
            }
        }
    }

    /// The two assertions held while the box is ticked. Dropping releases them.
    pub struct Held {
        name: CfStr,
        no_sleep: IOPMAssertionID,
        activity: IOPMAssertionID,
    }

    impl Held {
        pub fn new() -> Self {
            let name = CfStr::new(c"Green Chains keep awake");
            let kind = CfStr::new(c"PreventUserIdleSystemSleep");
            let mut no_sleep = K_IOPM_NULL_ASSERTION_ID;
            // SAFETY: both strings are valid CFStrings, no_sleep is a valid out pointer.
            let rc = unsafe {
                IOPMAssertionCreateWithName(
                    kind.0,
                    K_IOPM_ASSERTION_LEVEL_ON,
                    name.0,
                    &mut no_sleep,
                )
            };
            if rc != K_IO_RETURN_SUCCESS {
                eprintln!("green-chains-app: keep awake: no-sleep assertion failed ({rc:#x})");
                no_sleep = K_IOPM_NULL_ASSERTION_ID;
            }
            Self {
                name,
                no_sleep,
                activity: K_IOPM_NULL_ASSERTION_ID,
            }
        }

        /// Tell the system the user is active. Passing the id from the last
        /// call keeps one assertion going instead of making a new one.
        pub fn declare_activity(&mut self) {
            // SAFETY: name is a valid CFString, activity a valid in/out pointer.
            let rc = unsafe {
                IOPMAssertionDeclareUserActivity(
                    self.name.0,
                    K_IOPM_USER_ACTIVE_LOCAL,
                    &mut self.activity,
                )
            };
            if rc != K_IO_RETURN_SUCCESS {
                eprintln!("green-chains-app: keep awake: declare user activity failed ({rc:#x})");
            }
        }
    }

    impl Drop for Held {
        fn drop(&mut self) {
            for id in [self.activity, self.no_sleep] {
                if id != K_IOPM_NULL_ASSERTION_ID {
                    // SAFETY: id came from IOKit and is released once.
                    unsafe {
                        IOPMAssertionRelease(id);
                    }
                }
            }
        }
    }

    /// Seconds since the last keyboard or mouse input, as Teams and Slack see it.
    pub fn idle_seconds() -> f64 {
        // SAFETY: plain call with constant arguments.
        unsafe {
            CGEventSourceSecondsSinceLastEventType(
                K_CG_EVENT_SOURCE_STATE_HID_SYSTEM,
                K_CG_ANY_INPUT_EVENT_TYPE,
            )
        }
    }

    /// Move the cursor one pixel right and back. Needs the app to be allowed
    /// under Accessibility; otherwise macOS drops the events.
    pub fn nudge_cursor() {
        // SAFETY: every event created here is checked for null and released.
        unsafe {
            let probe = CGEventCreate(std::ptr::null());
            if probe.is_null() {
                return;
            }
            let at = CGEventGetLocation(probe);
            CFRelease(probe);
            for p in [
                CGPoint {
                    x: at.x + 1.0,
                    y: at.y,
                },
                at,
            ] {
                let ev = CGEventCreateMouseEvent(
                    std::ptr::null(),
                    K_CG_EVENT_MOUSE_MOVED,
                    p,
                    K_CG_MOUSE_BUTTON_LEFT,
                );
                if !ev.is_null() {
                    CGEventPost(K_CG_HID_EVENT_TAP, ev);
                    CFRelease(ev);
                }
            }
        }
    }
}
