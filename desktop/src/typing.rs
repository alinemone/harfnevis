//! Puts text into whatever program has the focus.

use std::time::Duration;

use anyhow::{Result, anyhow};
use enigo::{Direction, Enigo, Key, Keyboard, Settings};

/// The V key itself: with a Persian keyboard layout there is no letter "v" to press.
#[cfg(target_os = "windows")]
const V: Key = Key::Other(0x56);
#[cfg(target_os = "macos")]
const V: Key = Key::Other(9);
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const V: Key = Key::Unicode('v');

#[cfg(target_os = "macos")]
const PASTE_WITH: Key = Key::Meta;
#[cfg(not(target_os = "macos"))]
const PASTE_WITH: Key = Key::Control;

/// Releasing a key that nobody holds can open a menu (Alt, the Windows key).
#[cfg(target_os = "windows")]
fn held(key: Key) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_SHIFT};
    let code = match key {
        Key::Control => VK_CONTROL,
        Key::Alt => VK_MENU,
        Key::Shift => VK_SHIFT,
        _ => VK_LWIN,
    };
    // SAFETY: a plain Win32 call.
    unsafe { GetAsyncKeyState(i32::from(code)) < 0 }
}

#[cfg(not(target_os = "windows"))]
fn held(_: Key) -> bool {
    true
}

pub struct Typist {
    enigo: Enigo,
    paste: bool,
}

impl Typist {
    pub fn new(paste: bool) -> Result<Typist> {
        let enigo = Enigo::new(&Settings::default()).map_err(|e| anyhow!("this system does not allow typing into other programs: {e}"))?;
        Ok(Typist { enigo, paste })
    }

    pub fn write(&mut self, text: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        // For tests: into a file instead of the program in front.
        #[cfg(debug_assertions)]
        if let Some(path) = std::env::var_os("HARFNEVIS_TYPE_FILE") {
            use std::io::Write;
            return Ok(std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(text.as_bytes())?);
        }
        // Keys of the shortcut that are still held would turn the text into commands.
        for k in [Key::Control, Key::Alt, Key::Shift, Key::Meta].into_iter().filter(|k| held(*k)) {
            let _ = self.enigo.key(k, Direction::Release);
        }
        if self.paste { self.paste(text) } else { self.lines(text) }
    }

    /// Enter alone would send a message in a chat: Shift+Enter is a new line there and in editors.
    fn lines(&mut self, text: &str) -> Result<()> {
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                self.enigo.key(Key::Shift, Direction::Press)?;
                let pressed = self.enigo.key(Key::Return, Direction::Click);
                self.enigo.key(Key::Shift, Direction::Release)?;
                pressed?;
            }
            if !line.is_empty() {
                self.enigo.text(line).map_err(|e| anyhow!("cannot type: {e}"))?;
            }
        }
        Ok(())
    }

    /// Takes back what was typed last.
    pub fn delete(&mut self, text: &str) -> Result<()> {
        #[cfg(debug_assertions)]
        if let Some(path) = std::env::var_os("HARFNEVIS_TYPE_FILE") {
            let typed = std::fs::read_to_string(&path)?;
            return Ok(std::fs::write(path, typed.strip_suffix(text).unwrap_or(&typed))?);
        }
        for _ in text.chars() {
            self.enigo.key(Key::Backspace, Direction::Click)?;
        }
        Ok(())
    }

    /// Sends what was written, in a chat.
    pub fn enter(&mut self) -> Result<()> {
        #[cfg(debug_assertions)]
        if std::env::var_os("HARFNEVIS_TYPE_FILE").is_some() {
            return self.write("\n");
        }
        self.enigo.key(Key::Return, Direction::Click).map_err(|e| anyhow!("cannot press Enter: {e}"))
    }

    fn paste(&mut self, text: &str) -> Result<()> {
        let mut clipboard = arboard::Clipboard::new()?;
        let before = clipboard.get_text().ok();
        clipboard.set_text(text)?;
        std::thread::sleep(Duration::from_millis(40));
        self.enigo.key(PASTE_WITH, Direction::Press)?;
        let pressed = self.enigo.key(V, Direction::Click);
        self.enigo.key(PASTE_WITH, Direction::Release)?;
        pressed?;
        // The program reads the clipboard a moment later; then the user's own content comes back.
        std::thread::sleep(Duration::from_millis(400));
        if let Some(b) = before {
            clipboard.set_text(b)?;
        }
        Ok(())
    }
}
