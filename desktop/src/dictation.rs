//! Speak, and the text is typed into the program in front.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use anyhow::Result;
use harfnevis::app::{App, Dictation, Keep};
use harfnevis::audio::level;
use harfnevis::engine::Live;
use harfnevis::sql;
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
    let mut again = false;
    for c in commands {
        let settings = app.settings().dictation;
        let stop = match (&c, &active) {
            (Command::Finished, _) => {
                active = None;
                if std::mem::take(&mut again) {
                    let _ = me.send(Command::Toggle);
                    continue;
                }
                overlay(false);
                app.send(json!({"type": "dictation", "state": "off"}));
                continue;
            }
            // Held keys repeat: a second press means nothing then.
            (Command::Press(_), Some(_)) => !settings.hold,
            (Command::Release, Some(_)) => settings.hold,
            (Command::Toggle | Command::Switch, Some(_)) => true,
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
    let sql = mode == "sql";
    let mut opt = app.recognition(if sql { "en" } else { mode });
    let names = opt.vocabulary.clone();
    if sql {
        opt.vocabulary = sql::spoken_names(&names);
        opt.vocabulary.extend(sql::VOCABULARY.iter().map(ToString::to_string));
    }
    let rewrite = move |text: &str| if sql { sql::from_speech(text, &names) } else { text.trim_start().to_string() };
    // While the shortcut is held, typing would mix with it; and a query is only clear as a whole ("greater than ...
    // or equal to"). Then everything comes at the end.
    let at_end = settings.hold || sql;
    let mut typist = Typist::new(settings.paste)?;
    let quiet = AtomicU32::new(0);
    let audio = chunks.into_iter().take_while(|c| {
        app.send(json!({"type": "dictation", "state": "level", "level": level(c)}));
        quiet.fetch_add(1, Ordering::Relaxed) < FORGOTTEN
    });
    // With automatic language, a query is recognized as one; what follows it belongs to it, until another language.
    let (auto, mut query) = (mode == "auto", false);
    let names_too = app.settings().vocabulary;
    let (mut all, mut written, mut problem) = (String::new(), 0, None);
    let keep = settings.save.then_some(Keep { kind: "dictation", audio: false, rewrite: if sql { Some(Box::new(rewrite.clone())) } else { None } });
    app.live(audio, &opt, keep, |e| match e {
        Live::Partial { words } => {
            quiet.store(0, Ordering::Relaxed);
            app.send(json!({"type": "dictation", "state": "text", "text": rewrite(&format!("{}{}", if at_end { &all } else { "" }, join_words(words)))}));
        }
        Live::Commit { words } => {
            let said = join_words(words);
            let english = said.is_ascii();
            query = auto && english && (query || sql::is_query(&said));
            if query {
                all.push(' ');
                all.push_str(&sql::from_speech(&said, &names_too));
            } else {
                all.push_str(&said);
            }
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
    if sql {
        all = rewrite(&all);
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
    /// HARFNEVIS_TEST_SAY (recordings: fa.wav, sql.wav); skipped without them.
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
        let query = "select * from users where id = 5 ";
        for (file, mode, hold, want) in [("sql.wav", "sql", false, query), ("sql.wav", "auto", false, query), ("sql.wav", "sql", true, query), ("fa.wav", "auto", false, "این سند"), ("fa.wav", "fa", true, "این سند")] {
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
            commands.send(if hold { Command::Release } else { Command::Press(None) }).unwrap();
            wait("off");
            let typed = std::fs::read_to_string(&out).unwrap_or_default();
            println!("{file} {mode} hold={hold}: {typed}");
            assert!(typed.starts_with(want) && typed.ends_with(' '), "{typed:?}");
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
