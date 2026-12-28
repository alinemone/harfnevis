//! A mouse button as the dictation shortcut. The chosen button then works only for this: programs do not see it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::thread::JoinHandle;

use anyhow::{Context, Result};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Middle,
    Back,
    Forward,
}

impl Button {
    /// The names the settings page writes.
    pub fn parse(name: &str) -> Option<Button> {
        match name {
            "MouseMiddle" => Some(Button::Middle),
            "MouseBack" => Some(Button::Back),
            "MouseForward" => Some(Button::Forward),
            _ => None,
        }
    }
}

/// Decides what to keep from other programs: the button going down, and coming up only if they did not see it go
/// down. A lost release would leave the button held for the whole system.
#[cfg(any(target_os = "windows", target_os = "macos"))]
#[derive(Default)]
struct Taken(std::cell::Cell<bool>);

#[cfg(any(target_os = "windows", target_os = "macos"))]
impl Taken {
    fn take(&self, down: bool) -> bool {
        self.0.replace(down) || down
    }
}

/// Listens until dropped.
pub struct Grab {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Grab {
    /// `on` gets true when the button goes down and false when it comes up. It must return quickly.
    pub fn new(button: Button, on: impl Fn(bool) + Send + 'static) -> Result<Grab> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, started) = channel();
        let flag = stop.clone();
        let thread = std::thread::Builder::new().name("mouse".into()).spawn(move || {
            let failed = ready.clone();
            if let Err(e) = system::listen(button, on, &flag, move || drop(ready.send(Ok(())))) {
                let _ = failed.send(Err(e));
            }
        })?;
        started.recv().context("the mouse button cannot be used")??;
        Ok(Grab { stop, thread: Some(thread) })
    }
}

impl Drop for Grab {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(target_os = "windows")]
mod system {
    use std::cell::RefCell;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};

    use anyhow::{Result, bail};
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, HC_ACTION, KillTimer, MSG, MSLLHOOKSTRUCT, PM_REMOVE, PeekMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx,
        WH_MOUSE_LL, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_XBUTTONDOWN, WM_XBUTTONUP, WaitMessage,
    };

    use super::{Button, Taken};

    type Handler = (Button, Box<dyn Fn(bool)>, Taken);

    thread_local! {
        // Windows calls the hook on the thread that installed it.
        static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn hook(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            // SAFETY: for HC_ACTION of this hook, `data` points to an MSLLHOOKSTRUCT.
            let high = unsafe { (*(data as *const MSLLHOOKSTRUCT)).mouseData } >> 16;
            let side = if high == 1 { Button::Back } else { Button::Forward };
            let event = match message as u32 {
                WM_MBUTTONDOWN => Some((Button::Middle, true)),
                WM_MBUTTONUP => Some((Button::Middle, false)),
                WM_XBUTTONDOWN => Some((side, true)),
                WM_XBUTTONUP => Some((side, false)),
                _ => None,
            };
            let mine = event.is_some_and(|(button, down)| {
                HANDLER.with_borrow(|h| match h {
                    Some((b, on, taken)) if *b == button && taken.take(down) => {
                        on(down);
                        true
                    }
                    _ => false,
                })
            });
            if mine {
                return 1;
            }
        }
        // SAFETY: passes on exactly what came in.
        unsafe { CallNextHookEx(null_mut(), code, message, data) }
    }

    pub fn listen(button: Button, on: impl Fn(bool) + 'static, stop: &AtomicBool, ready: impl FnOnce()) -> Result<()> {
        HANDLER.set(Some((button, Box::new(on), Taken::default())));
        // SAFETY: plain Win32 calls; the hook is removed on the thread that installed it, before it ends.
        unsafe {
            // All mouse input waits for this thread, also while recognition keeps the processor busy.
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            let h = SetWindowsHookExW(WH_MOUSE_LL, Some(hook), GetModuleHandleW(std::ptr::null()), 0);
            if h.is_null() {
                bail!("Windows refused to watch the mouse: {}", std::io::Error::last_os_error());
            }
            ready();
            // The timer wakes the loop to look at `stop`.
            let timer = SetTimer(null_mut(), 0, 200, None);
            let mut msg: MSG = std::mem::zeroed();
            while !stop.load(Ordering::Relaxed) {
                WaitMessage();
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&msg);
                }
            }
            KillTimer(null_mut(), timer);
            UnhookWindowsHookEx(h);
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use anyhow::{Result, anyhow};
    use core_foundation::runloop::{CFRunLoop, kCFRunLoopDefaultMode};
    use core_graphics::event::{CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType, CallbackResult, EventField};

    use super::{Button, Taken};

    pub fn listen(button: Button, on: impl Fn(bool) + 'static, stop: &AtomicBool, ready: impl FnOnce()) -> Result<()> {
        let number = match button {
            Button::Middle => 2,
            Button::Back => 3,
            Button::Forward => 4,
        };
        let taken = Taken::default();
        CGEventTap::with_enabled(
            CGEventTapLocation::HID,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            vec![CGEventType::OtherMouseDown, CGEventType::OtherMouseUp],
            |_, kind, event| {
                if event.get_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER) != number {
                    return CallbackResult::Keep;
                }
                let down = match kind {
                    CGEventType::OtherMouseDown => true,
                    CGEventType::OtherMouseUp => false,
                    _ => return CallbackResult::Keep,
                };
                if !taken.take(down) {
                    return CallbackResult::Keep;
                }
                on(down);
                CallbackResult::Drop
            },
            || {
                ready();
                while !stop.load(Ordering::Relaxed) {
                    // SAFETY: a constant of the system.
                    CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, Duration::from_millis(200), false);
                }
            },
        )
        .map_err(|()| anyhow!("allow Harfnevis under Privacy & Security > Accessibility, then choose the button again"))
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use anyhow::{Context, Result};
    use x11rb::connection::Connection;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{ButtonIndex, ConnectionExt, EventMask, GrabMode, ModMask};

    use super::Button;

    pub fn listen(button: Button, on: impl Fn(bool) + 'static, stop: &AtomicBool, ready: impl FnOnce()) -> Result<()> {
        let number: u8 = match button {
            Button::Middle => 2,
            Button::Back => 8,
            Button::Forward => 9,
        };
        let (x, screen) = x11rb::connect(None).context("mouse buttons need X11")?;
        let root = x.setup().roots[screen].root;
        x.grab_button(
            false,
            root,
            EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE,
            GrabMode::ASYNC,
            GrabMode::ASYNC,
            x11rb::NONE,
            x11rb::NONE,
            ButtonIndex::from(number),
            ModMask::ANY,
        )?
        .check()
        .context("another program already uses this mouse button")?;
        ready();
        while !stop.load(Ordering::Relaxed) {
            while let Some(e) = x.poll_for_event()? {
                match e {
                    Event::ButtonPress(b) if b.detail == number => on(true),
                    Event::ButtonRelease(b) if b.detail == number => on(false),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        Ok(()) // closing the connection releases the button
    }
}

#[cfg(all(test, any(target_os = "windows", target_os = "macos")))]
mod taken {
    use super::Taken;

    #[test]
    fn a_release_is_kept_only_after_its_press() {
        let t = Taken::default();
        assert!(!t.take(false), "pressed before the grab: the release must get through");
        assert!(t.take(true) && t.take(false));
        assert!(!t.take(false));
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, mouse_event};

    fn click(flags: u32) {
        // SAFETY: a plain Win32 call.
        unsafe { mouse_event(flags, 0, 0, if flags & (MOUSEEVENTF_XDOWN | MOUSEEVENTF_XUP) != 0 { 2 } else { 0 }, 0) }
    }

    /// Sends real clicks of a side button, which the grab swallows. All mouse input of the computer passes through the
    /// grab, so it must answer at once: any delay makes the whole system feel frozen.
    /// Needs a desktop: cargo test -- --ignored
    #[test]
    #[ignore]
    fn takes_a_side_button_at_once() {
        let (tx, rx) = channel();
        let grab = Grab::new(Button::Forward, move |down| tx.send((down, Instant::now())).unwrap()).unwrap();
        let mut worst = Duration::ZERO;
        for i in 0..12 {
            std::thread::sleep(Duration::from_millis(40 + i * 7));
            for (flag, down) in [(MOUSEEVENTF_XDOWN, true), (MOUSEEVENTF_XUP, false)] {
                let sent = Instant::now();
                click(flag);
                let (got, at) = rx.recv_timeout(Duration::from_secs(3)).unwrap();
                assert_eq!(got, down);
                worst = worst.max(at.duration_since(sent));
            }
        }
        println!("slowest answer: {worst:?}");
        let stopping = Instant::now();
        drop(grab);
        println!("stopped in {:?}", stopping.elapsed());
        assert!(worst < Duration::from_millis(30), "{worst:?}");
    }

    /// Choosing a button in the settings starts the grab while that button is still down. Its release must get through:
    /// otherwise Windows believes the button is held for ever, and every click goes to the window it was pressed in.
    #[test]
    #[ignore]
    fn lets_go_of_a_button_that_was_already_down() {
        const FORWARD: i32 = 6; // VK_XBUTTON2
        // SAFETY: a plain Win32 call.
        let held = || unsafe { GetAsyncKeyState(FORWARD) } < 0;
        click(MOUSEEVENTF_XDOWN);
        std::thread::sleep(Duration::from_millis(100));
        assert!(held(), "the test could not press the button");
        let (tx, rx) = channel();
        let grab = Grab::new(Button::Forward, move |down| tx.send(down).unwrap()).unwrap();
        click(MOUSEEVENTF_XUP);
        std::thread::sleep(Duration::from_millis(100));
        let stuck = held();
        drop(grab);
        click(MOUSEEVENTF_XUP); // leave the computer as it was
        assert!(!stuck, "Windows still thinks the button is down");
        assert_eq!(rx.try_iter().count(), 0);
    }
}
