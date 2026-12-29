//! What the server and the desktop app share: settings, the archive, the work queue and the watched folders.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::audio::{AudioReader, WavWriter, known_extension, result_path};
use crate::engine::{Engine, Live, Recognition, lock};
use crate::store::{Item, NewItem, Store};
use crate::text::{Replacement, Segment, Word, replace, export, join_words, segments};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// A language code, or "auto".
    pub language: String,
    /// Names and terms the recognizer should prefer.
    pub vocabulary: Vec<String>,
    pub replace: Vec<Replacement>,
    /// Keep the recordings, to listen again. Without it only the text stays.
    pub keep_audio: bool,
    pub watch: Vec<Watch>,
    pub dictation: Dictation,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Watch {
    pub dir: PathBuf,
    /// Written next to each recording: txt, srt, vtt, json.
    pub formats: Vec<String>,
}

/// Typing by voice into other programs (desktop app).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Dictation {
    /// Keys ("Ctrl+Alt+Space") or a mouse button ("MouseBack").
    pub hotkey: String,
    /// What `hotkey` writes: a language code, "auto", or "" for the language from the settings.
    pub mode: String,
    /// More shortcuts, each with a mode of its own.
    pub shortcuts: Vec<Shortcut>,
    /// Talk while the key is held; otherwise press once to start and once to stop.
    pub hold: bool,
    /// Insert through the clipboard instead of typing: for programs that drop typed characters.
    pub paste: bool,
    /// Keep dictated texts in the archive.
    pub save: bool,
    /// Spoken punctuation, new lines and "delete that".
    pub commands: bool,
    /// Show the small bar.
    pub bar: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Shortcut {
    pub hotkey: String,
    pub mode: String,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { language: "auto".into(), vocabulary: vec![], replace: vec![], keep_audio: true, watch: vec![], dictation: Default::default() }
    }
}

impl Default for Dictation {
    fn default() -> Dictation {
        Dictation { hotkey: "Ctrl+Alt+Space".into(), mode: String::new(), shortcuts: vec![], hold: false, paste: false, save: true, bar: true, commands: true }
    }
}

pub struct App {
    pub data: PathBuf,
    /// A newer version that can be installed (desktop app).
    pub update: Mutex<Option<String>>,
    pub engine: Engine,
    pub store: Store,
    settings: RwLock<Settings>,
    /// JSON messages for everyone who shows the app's state.
    pub events: broadcast::Sender<Value>,
    wake: (Mutex<bool>, Condvar),
    /// The item to stop working on.
    cancelled: AtomicI64,
}

pub fn default_data_dir() -> PathBuf {
    directories::ProjectDirs::from("", "", "harfnevis").map_or_else(|| PathBuf::from("harfnevis-data"), |d| d.data_local_dir().to_path_buf())
}

impl App {
    pub fn open(data: PathBuf, threads: Option<usize>) -> Result<Arc<App>> {
        std::fs::create_dir_all(data.join("media")).with_context(|| format!("cannot create {}", data.display()))?;
        let mut settings: Settings = match std::fs::read(data.join("settings.json")) {
            Ok(b) => serde_json::from_slice(&b).context("settings.json is damaged")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(e) => return Err(e).context("cannot read settings.json"),
        };
        // Versions before 0.2 had a mode for SQL.
        let d = &mut settings.dictation;
        d.shortcuts.retain(|s| s.mode != "sql");
        if d.mode == "sql" {
            d.mode.clear();
        }
        Ok(Arc::new(App {
            engine: Engine::new(data.join("models"), threads)?,
            store: Store::open(&data.join("archive.db"))?,
            settings: RwLock::new(settings),
            update: Mutex::default(),
            events: broadcast::channel(256).0,
            wake: Default::default(),
            cancelled: AtomicI64::new(0),
            data,
        }))
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_settings(&self, mut s: Settings) -> Result<()> {
        s.vocabulary = s.vocabulary.iter().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect();
        let mut keys: Vec<&str> = s.dictation.shortcuts.iter().map(|k| k.hotkey.as_str()).chain([s.dictation.hotkey.as_str()]).collect();
        keys.sort_unstable();
        if let Some(k) = keys.windows(2).find(|k| k[0] == k[1]) {
            bail!("the shortcut {} is used twice", k[0]);
        }
        s.replace.retain(|r| !r.from.trim().is_empty() && !r.to.is_empty());
        for w in &s.watch {
            if !w.dir.is_dir() {
                bail!("the folder does not exist: {}", w.dir.display());
            }
            if let Some(f) = w.formats.iter().find(|f| export(&[], f).is_none()) {
                bail!("unknown format '{f}'");
            }
        }
        let mut tmp = tempfile::NamedTempFile::new_in(&self.data)?;
        serde_json::to_writer_pretty(&mut tmp, &s)?;
        tmp.persist(self.data.join("settings.json"))?;
        *self.settings.write().unwrap_or_else(|e| e.into_inner()) = s.clone();
        self.send(json!({"type": "settings", "settings": s}));
        Ok(())
    }

    /// Recognition with the user's vocabulary, in `lang` or (when empty) the language from the settings.
    pub fn recognition(&self, lang: &str) -> Recognition {
        let s = self.settings();
        Recognition { lang: if lang.is_empty() { s.language } else { lang.into() }, vocabulary: s.vocabulary, beam: None }
    }

    pub fn send(&self, message: Value) {
        let _ = self.events.send(message); // an error only means that nobody listens
    }

    pub fn announce(&self, id: i64) -> Result<Option<Item>> {
        let item = self.store.get(id)?;
        if let Some(i) = &item {
            self.send(json!({"type": "item", "item": i}));
        }
        Ok(item)
    }

    /// Takes over an uploaded file and queues it.
    pub fn import(&self, tmp: tempfile::TempPath, name: &str, lang: &str) -> Result<Item> {
        let Some(ext) = known_extension(name) else { bail!("'{name}' is not a supported audio or video type") };
        let title = Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or(name);
        let id = self.store.add(&NewItem { kind: "file", title, lang, media: None, owned: true, export: "" }, "importing")?;
        let path = self.media_path(id, ext);
        if let Err(e) = tmp.persist(&path) {
            self.store.delete(id)?;
            return Err(e.into());
        }
        self.store.set_media(id, Some(&path))?;
        self.enqueue(id, lang)
    }

    pub fn media_path(&self, id: i64, ext: &str) -> PathBuf {
        self.data.join("media").join(format!("{id}.{ext}"))
    }

    fn enqueue(&self, id: i64, lang: &str) -> Result<Item> {
        self.store.queue(id, lang)?;
        self.wake_worker();
        self.announce(id)?.context("the item is gone")
    }

    pub fn retry(&self, id: i64, lang: &str) -> Result<bool> {
        let ok = self.store.requeue(id, lang)?;
        if ok {
            self.wake_worker();
            self.announce(id)?;
        }
        Ok(ok)
    }

    fn wake_worker(&self) {
        *lock(&self.wake.0) = true;
        self.wake.1.notify_all();
    }

    pub fn delete(&self, id: i64) -> Result<bool> {
        let Some(item) = self.store.get(id)? else { return Ok(false) };
        self.cancelled.store(id, Ordering::Relaxed);
        self.store.delete(id)?;
        if let (Some(m), true) = (&item.media, item.owned) {
            // Windows refuses while the worker or a player has it open; `start` sweeps up what stays.
            let _ = std::fs::remove_file(m);
        }
        self.send(json!({"type": "deleted", "id": id}));
        Ok(true)
    }

    /// Starts the background work: the queue and the watched folders.
    pub fn start(self: &Arc<App>) -> Result<()> {
        self.store.requeue_interrupted()?;
        self.sweep_media()?;
        let app = self.clone();
        std::thread::Builder::new().name("transcribe".into()).spawn(move || app.work())?;
        let app = self.clone();
        std::thread::Builder::new().name("watch".into()).spawn(move || app.watch())?;
        Ok(())
    }

    /// Recordings of deleted items that could not be removed at the time.
    fn sweep_media(&self) -> Result<()> {
        for e in std::fs::read_dir(self.data.join("media"))? {
            let path = e?.path();
            let id = path.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse().ok());
            if let Some(id) = id
                && self.store.get(id)?.is_none()
            {
                let _ = std::fs::remove_file(path);
            }
        }
        Ok(())
    }

    fn work(&self) {
        loop {
            // Without a model the queue waits; installing one wakes it up.
            let next = if self.engine.ready() { self.store.next_queued() } else { Ok(None) };
            match next {
                Ok(Some(item)) => {
                    let _ = self.announce(item.id);
                    if let Err(e) = self.process(&item) {
                        let _ = self.store.fail(item.id, &format!("{e:#}"));
                    }
                    let _ = self.announce(item.id);
                    continue;
                }
                Ok(None) => self.engine.unload_idle(Duration::from_secs(300)),
                Err(e) => eprintln!("archive: {e:#}"),
            }
            let mut woken = lock(&self.wake.0);
            if !*woken {
                woken = self.wake.1.wait_timeout(woken, Duration::from_secs(30)).unwrap_or_else(|e| e.into_inner()).0;
            }
            *woken = false;
        }
    }

    fn process(&self, item: &Item) -> Result<()> {
        let path = item.media.as_ref().context("the recording is gone")?;
        let audio = AudioReader::open_path(path)?;
        let total = audio.duration.unwrap_or(0.0);
        let mut last = 0.0;
        let t = self.engine.transcribe(audio, &self.recognition(&item.lang), |words, position| {
            if total > 0.0 && position - last > 1.0 {
                last = position;
                self.send(json!({"type": "progress", "id": item.id, "done": (position / total).min(1.0), "text": join_words(words)}));
            }
            self.cancelled.load(Ordering::Relaxed) != item.id
        })?;
        let segs = segments(&replace(&t.words, &self.settings().replace));
        for f in item.export.split(',').filter(|f| !f.is_empty()) {
            let out = result_path(path, f);
            std::fs::write(&out, export(&segs, f).unwrap_or_default()).with_context(|| format!("cannot write {}", out.display()))?;
        }
        self.store.finish(item.id, &t.lang, t.duration, &segs)?;
        if item.owned && !self.settings().keep_audio {
            self.store.set_media(item.id, None)?;
            std::fs::remove_file(path)?;
        }
        Ok(())
    }

    /// Looks into the watched folders every few seconds. (Plain looking also works on network drives and in containers.)
    fn watch(&self) {
        // Size at the last look: a file is taken once it has stopped growing.
        let mut sizes: HashMap<PathBuf, u64> = HashMap::new();
        loop {
            std::thread::sleep(Duration::from_secs(3));
            let mut seen = HashMap::new();
            for w in self.settings().watch {
                for e in std::fs::read_dir(&w.dir).into_iter().flatten().flatten() {
                    let path = e.path();
                    let name = e.file_name().to_string_lossy().into_owned();
                    let Ok(meta) = e.metadata() else { continue };
                    if !meta.is_file() || meta.len() == 0 || known_extension(&name).is_none() {
                        continue;
                    }
                    if sizes.get(&path) == Some(&meta.len())
                        && let Err(e) = self.take_watched(&path, &w.formats)
                    {
                        eprintln!("{}: {e:#}", path.display());
                    }
                    seen.insert(path, meta.len());
                }
            }
            sizes = seen;
        }
    }

    fn take_watched(&self, path: &Path, formats: &[String]) -> Result<()> {
        // Done before (also by an earlier installation): its text is there already.
        if formats.iter().any(|f| result_path(path, f).exists()) || self.store.has_media(path)? {
            return Ok(());
        }
        let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("?");
        let id = self.store.add(&NewItem { kind: "watch", title, lang: "", media: Some(path), owned: false, export: &formats.join(",") }, "queued")?;
        self.wake_worker();
        self.announce(id)?;
        Ok(())
    }

    /// Live recognition that can keep its result in the archive. Blocks until `audio` ends; returns the kept item.
    pub fn live(&self, audio: impl IntoIterator<Item = Vec<f32>>, opt: &Recognition, keep: Option<Keep>, mut on_event: impl FnMut(&Live)) -> Result<Option<i64>> {
        let record = keep.as_ref().is_some_and(|k| k.audio) && self.settings().keep_audio;
        let tmp = tempfile::Builder::new().suffix(".wav").tempfile_in(&self.data)?.into_temp_path();
        let mut wav = if record { Some(WavWriter::create(&tmp)?) } else { None };
        let (mut samples, mut words, mut lang, mut failed) = (0usize, Vec::<Word>::new(), String::new(), None);
        let audio = audio.into_iter().inspect(|c| {
            samples += c.len();
            if let Some(w) = &mut wav
                && let Err(e) = w.write(c)
            {
                failed = Some(e);
            }
        });
        let rules = self.settings().replace;
        self.engine.live(audio, opt, |e| {
            let e = e.map(|w| replace(w, &rules));
            match &e {
                Live::Ready { lang: l } => lang.clone_from(l),
                Live::Commit { words: w } => words.extend_from_slice(w),
                Live::Replace { words: w } => words.clone_from(w),
                Live::Partial { .. } => {}
            }
            on_event(&e);
        })?;
        let segs = segments(&words);
        let Some(keep) = keep.filter(|_| !segs.is_empty()) else { return Ok(None) };
        let title: String = segs[0].text.split_whitespace().take(8).collect::<Vec<_>>().join(" ");
        let id = self.store.add(&NewItem { kind: keep.kind, title: &title, lang: &lang, media: None, owned: true, export: "" }, "working")?;
        if let Some(e) = failed {
            eprintln!("cannot save the recording: {e}");
        } else if let Some(w) = wav {
            w.finish()?;
            let path = self.media_path(id, "wav");
            tmp.persist(&path)?;
            self.store.set_media(id, Some(&path))?;
        }
        self.store.finish(id, &lang, samples as f32 / crate::RATE as f32, &segs)?;
        self.announce(id)?;
        Ok(Some(id))
    }

    /// Keeps a finished text, without a recording.
    pub fn keep_text(&self, kind: &str, lang: &str, duration: f32, text: &str) -> Result<()> {
        let title: String = text.split_whitespace().take(8).collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            return Ok(());
        }
        let id = self.store.add(&NewItem { kind, title: &title, lang, media: None, owned: true, export: "" }, "working")?;
        let seg = Segment { start: 0.0, end: duration, text: text.trim().into(), para: true, words: vec![] };
        self.store.finish(id, lang, duration, &[seg])?;
        self.announce(id)?;
        Ok(())
    }

    /// Downloads a model in the background and reports on `events`.
    pub fn install_model(self: &Arc<App>, id: &str) {
        let (app, id) = (self.clone(), id.to_string());
        std::thread::spawn(move || {
            let mut last = 0;
            let r = app.engine.install(&id, |done, total| {
                if done - last > 300_000 || done == total {
                    last = done;
                    app.send(json!({"type": "install", "id": id, "done": done, "total": total}));
                }
            });
            app.wake_worker();
            app.send(match r {
                Ok(()) => json!({"type": "installed", "id": id}),
                Err(e) => json!({"type": "install_failed", "id": id, "error": format!("{e:#}")}),
            });
        });
    }
}

pub struct Keep {
    pub kind: &'static str,
    /// Also the recording, unless the settings say not to.
    pub audio: bool,
}
