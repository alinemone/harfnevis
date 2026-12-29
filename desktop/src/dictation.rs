//! Speak, and the text is typed into the program in front.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use anyhow::Result;
use harfnevis::app::{App, Dictation, Keep};
use harfnevis::audio::level;
use harfnevis::engine::Live;
use harfnevis::text::join_words;
use serde_json::json;

use crate::mic;
use crate::typing::Typist;

/// Pieces of 100 ms without a new word after which a forgotten dictation ends by itself.
const FORGOTTEN: u32 = 600;

pub enum Command {
    /// The shortcut went down; the mode it writes in, or None for the one from the settings.
    Press(Option<String>),
    Release,
    /// Start or stop, whatever the settings say about holding (tray menu).
    Toggle,
    /// Finish what is being said, then press Enter in the program in front.
    Send,
    /// Another mode was chosen in the settings or on the small window: go on in that one.
    Switch,
    Finished,
}

/// Handles the shortcut on a thread of its own, one command after the other. `overlay` shows or hides the small window.
pub fn start(app: Arc<App>, overlay: impl Fn(bool) + Send + 'static) -> Result<Sender<Command>> {
    let (tx, rx) = channel();
    let me = tx.clone();
    std::thread::Builder::new().name("dictation".into()).spawn(move || run(&app, &rx, &me, &overlay))?;
    Ok(tx)
}

fn run(app: &Arc<App>, commands: &Receiver<Command>, me: &Sender<Command>, overlay: &dyn Fn(bool)) {
    // Some(Some(stop)): listening; Some(None): finishing the text.
    let mut active: Option<Option<Box<dyn FnOnce() + Send>>> = None;
    let (mut again, mut enter) = (false, false);
    for c in commands {
        let settings = app.settings().dictation;
        let stop = match (&c, &active) {
            (Command::Finished, _) => {
                active = None;
                if std::mem::take(&mut again) {
                    let _ = me.send(Command::Toggle);
                    continue;
                }
                if std::mem::take(&mut enter) {
                    press_enter(app, &settings);
                }
                overlay(false);
                app.send(json!({"type": "dictation", "state": "off"}));
                continue;
            }
            // Held keys repeat: a second press means nothing then.
            (Command::Press(_), Some(_)) => !settings.hold,
            (Command::Release, Some(_)) => settings.hold,
            (Command::Toggle | Command::Switch, Some(_)) => true,
            (Command::Send, Some(_)) => {
                enter = true;
                true
            }
            (Command::Send, None) => {
                press_enter(app, &settings);
                continue;
            }
            (Command::Release | Command::Switch, None) => continue,
            (Command::Press(_) | Command::Toggle, None) => {
                let mode = match c {
                    Command::Press(Some(mode)) => mode,
                    _ => settings.mode.clone(),
                };
                let mode = if mode.is_empty() { app.settings().language } else { mode };
                match begin(app, settings, mode.clone(), me.clone()) {
                    Ok(stop) => {
                        active = Some(Some(stop));
                        app.send(json!({"type": "dictation", "state": "listening", "mode": mode}));
                        overlay(true);
                    }
                    Err(e) => app.send(json!({"type": "notice", "text": format!("{e:#}")})),
                }
                continue;
            }
        };
        if stop {
            again = matches!(c, Command::Switch);
        }
        if stop && let Some(stop) = active.as_mut().and_then(Option::take) {
            app.send(json!({"type": "dictation", "state": "finishing"}));
            stop();
        }
    }
}

fn press_enter(app: &App, settings: &Dictation) {
    if let Err(e) = Typist::new(settings.paste).and_then(|mut t| t.enter()) {
        app.send(json!({"type": "notice", "text": format!("{e:#}")}));
    }
}

fn begin(app: &Arc<App>, settings: Dictation, mode: String, me: Sender<Command>) -> Result<Box<dyn FnOnce() + Send>> {
    let capture = mic::open()?;
    let app = app.clone();
    std::thread::Builder::new().name("dictate".into()).spawn(move || {
        if let Err(e) = dictate(&app, capture.chunks, &settings, &mode) {
            app.send(json!({"type": "notice", "text": format!("{e:#}")}));
        }
        let _ = me.send(Command::Finished);
    })?;
    Ok(capture.stop)
}

fn dictate(app: &App, chunks: Receiver<Vec<f32>>, settings: &Dictation, mode: &str) -> Result<()> {
    // While the shortcut is held, typing would mix with it: everything comes at the end.
    let at_end = settings.hold;
    let mut typist = Typist::new(settings.paste)?;
    let quiet = AtomicU32::new(0);
    let audio = chunks.into_iter().take_while(|c| {
        app.send(json!({"type": "dictation", "state": "level", "level": level(c)}));
        quiet.fetch_add(1, Ordering::Relaxed) < FORGOTTEN
    });
    let (mut all, mut written, mut problem) = (String::new(), 0, None);
    let keep = settings.save.then_some(Keep { kind: "dictation", audio: false });
    app.live(audio, &app.recognition(mode), keep, |e| match e {
        Live::Partial { words } => {
            quiet.store(0, Ordering::Relaxed);
            app.send(json!({"type": "dictation", "state": "text", "text": format!("{all}{}", join_words(words)).trim_start()}));
        }
        Live::Commit { words } => {
            all.push_str(&join_words(words));
            if written == 0 {
                all = all.trim_start().to_string();
            }
            if !at_end && problem.is_none() {
                problem = typist.write(&all[written..]).err();
                written = all.len();
            }
        }
        Live::Ready { .. } | Live::Replace { .. } => {}
    })?;
    if let Some(e) = problem {
        return Err(e);
    }
    // A space, so that the next dictation can follow directly.
    if !all.is_empty() {
        all.push(' ');
    }
    typist.write(&all[written..])
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// The whole way from the shortcut to the typed text. Needs HARFNEVIS_TEST_DATA (a data folder with models) and
    /// HARFNEVIS_TEST_SAY (a folder with fa.wav); skipped without them.
    #[test]
    fn shortcut_to_text() {
        let (Some(data), Some(say)) = (std::env::var_os("HARFNEVIS_TEST_DATA"), std::env::var_os("HARFNEVIS_TEST_SAY")) else { return };
        let say = std::path::PathBuf::from(say);
        let out = std::env::temp_dir().join(format!("harfnevis-test-{}.txt", std::process::id()));
        let app = App::open(data.into(), None).unwrap();
        let mut settings = app.settings();
        settings.language = "auto".into();
        settings.vocabulary.clear();
        let commands = start(app.clone(), |_| {}).unwrap();
        let mut events = app.events.subscribe();
        let mut wait = |state: &str| {
            for _ in 0..3000 {
                match events.try_recv() {
                    Ok(e) if e["type"] == "notice" => panic!("{e}"),
                    Ok(e) if e["state"] == state => return,
                    Ok(_) => {}
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
            panic!("never {state}");
        };
        for (file, mode, hold, send) in [("fa.wav", "auto", false, false), ("fa.wav", "fa", true, false), ("fa.wav", "fa", false, true)] {
            let _ = std::fs::remove_file(&out);
            // SAFETY: the only test of this program that uses the environment.
            unsafe {
                std::env::set_var("HARFNEVIS_MIC_FILE", say.join(file));
                std::env::set_var("HARFNEVIS_TYPE_FILE", &out);
            }
            settings.dictation.hold = hold;
            settings.dictation.save = false;
            app.set_settings(settings.clone()).unwrap();
            commands.send(Command::Press(Some(mode.into()))).unwrap();
            wait("listening");
            std::thread::sleep(Duration::from_secs(6));
            commands.send(if send { Command::Send } else if hold { Command::Release } else { Command::Press(None) }).unwrap();
            wait("off");
            let typed = std::fs::read_to_string(&out).unwrap_or_default();
            println!("{file} {mode} hold={hold}: {typed}");
            assert!(typed.starts_with("این سند") && typed.ends_with(if send { " \n" } else { " " }), "{typed:?}");
        }
        // Another mode chosen while speaking: it goes on in that one.
        commands.send(Command::Press(Some("fa".into()))).unwrap();
        wait("listening");
        commands.send(Command::Switch).unwrap();
        wait("listening");
        commands.send(Command::Toggle).unwrap();
        wait("off");
        let _ = std::fs::remove_file(&out);
    }
}
