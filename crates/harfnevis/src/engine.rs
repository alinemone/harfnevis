//! Model files (download, verify, unpack, load on first use) and recognition.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tinyasr::{Event, Models, Options, Session, Transcription, lid};

use crate::RATE;
use crate::catalog::{FILES, REVISION, Remote};
use crate::text::Word;

const VAD: &str = "silero_vad.onnx";
const LID: &str = "tinylid.bin";
const PARA: &str = "tinypar.tpar";
/// How strongly the personal vocabulary is preferred.
const VOCABULARY_SCORE: f32 = tinyasr::DEFAULT_CONTEXT_SCORE;

pub struct Engine {
    dir: PathBuf,
    threads: usize,
    /// With the time of the last use.
    loaded: Mutex<HashMap<String, (Arc<Models>, Instant)>>,
    lid: Mutex<Option<(Arc<lid::Model>, Instant)>>,
    downloading: Mutex<()>,
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Once before any download.
pub fn init_tls() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
}

fn base(lang: &str) -> String {
    lang.trim().split(['-', '_']).next().unwrap_or("").to_ascii_lowercase()
}

/// The models that can be installed: (id, size in bytes). The id is its languages: "en-fa".
pub fn available() -> impl Iterator<Item = (&'static str, u64)> {
    FILES.iter().filter_map(|r| Some((r.file.strip_suffix(".tzf.gz")?, r.size)))
}

/// The model to install for a language ("de") or for a model id ("fr-de").
pub fn model_named(name: &str) -> Option<&'static str> {
    available().map(|(id, _)| id).find(|id| *id == name && id.contains('-')).or_else(|| model_for(name))
}

/// The best model for a language.
pub fn model_for(lang: &str) -> Option<&'static str> {
    let lang = base(lang);
    match lang.as_str() {
        // As accurate as "fa" alone, and it also covers English.
        "fa" | "en" => Some("en-fa"),
        _ => available().map(|(id, _)| id).filter(|id| id.split('-').any(|l| l == lang)).min_by_key(|id| id.len()),
    }
}

impl Engine {
    pub fn new(dir: PathBuf, threads: Option<usize>) -> Result<Engine> {
        std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
        // More threads are a little faster, but take the processor from what else the user is doing.
        let threads = threads.unwrap_or_else(|| (std::thread::available_parallelism().map_or(2, |n| n.get()) / 2).clamp(1, 2));
        Ok(Engine { dir, threads, loaded: Default::default(), lid: Default::default(), downloading: Default::default() })
    }

    pub fn installed(&self) -> Vec<String> {
        let mut ids: Vec<String> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".tzf").map(String::from))
            .collect();
        ids.sort();
        ids
    }

    /// Languages of the installed models.
    pub fn languages(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for id in self.installed() {
            for l in id.split('-') {
                if !out.iter().any(|o| o == l) {
                    out.push(l.into());
                }
            }
        }
        out
    }

    pub fn ready(&self) -> bool {
        !self.installed().is_empty() && self.dir.join(VAD).exists() && self.dir.join(LID).exists()
    }

    /// Downloads a model and the shared helper files that are still missing. `progress`: bytes done, bytes in total.
    pub fn install(&self, id: &str, mut progress: impl FnMut(u64, u64)) -> Result<()> {
        let main = format!("{id}.tzf.gz");
        if !FILES.iter().any(|r| r.file == main) {
            bail!("there is no model '{id}'");
        }
        let _one_at_a_time = lock(&self.downloading);
        let names = [format!("{VAD}.gz"), format!("{LID}.gz"), format!("{PARA}.gz"), main];
        let missing = |r: &&Remote| names.iter().any(|n| n == r.file) && !self.dir.join(r.file.trim_end_matches(".gz")).exists();
        let todo: Vec<&Remote> = FILES.iter().filter(missing).collect();
        let total = todo.iter().map(|r| r.size).sum();
        let mut before = 0;
        for r in todo {
            self.download(r, |n| progress(before + n, total)).with_context(|| format!("downloading {}", r.file))?;
            before += r.size;
        }
        Ok(())
    }

    fn download(&self, r: &Remote, mut progress: impl FnMut(u64)) -> Result<()> {
        // Fails only when a provider is already set, which is as good. (ring rather than aws-lc: it builds everywhere.)
        init_tls();
        let from = std::env::var("HARFNEVIS_MODEL_URL")
            .unwrap_or_else(|_| format!("https://huggingface.co/TelegramMessenger/TinyASR/resolve/{REVISION}/models"));
        let url = format!("{}/{}", from.trim_end_matches('/'), r.file);
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .build()
            .into();
        let mut data: Vec<u8> = Vec::with_capacity(r.size as usize);
        // Slow connections drop: continue where the last attempt stopped.
        let mut failures = 0;
        while (data.len() as u64) < r.size {
            let got = data.len();
            let mut attempt = || -> Result<()> {
                let res = agent.get(&url).header("Range", format!("bytes={got}-")).call()?;
                if res.status() != 206 {
                    data.clear();
                }
                let mut body = res.into_body().into_reader().take(r.size - data.len() as u64);
                let mut buf = [0u8; 64 * 1024];
                loop {
                    let n = body.read(&mut buf)?;
                    if n == 0 {
                        return Ok(());
                    }
                    data.extend_from_slice(&buf[..n]);
                    progress(data.len() as u64);
                }
            };
            let result = attempt();
            failures = if data.len() > got { 0 } else { failures + 1 };
            if failures >= 4 {
                return Err(result.err().unwrap_or_else(|| anyhow!("the server sent no data")));
            }
            if result.is_err() {
                std::thread::sleep(Duration::from_secs(1 + failures));
            }
        }
        let sum: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        if sum != r.sha256 {
            bail!("the downloaded file is damaged (wrong checksum)");
        }
        let mut tmp = tempfile::NamedTempFile::new_in(&self.dir)?;
        std::io::copy(&mut flate2::read::GzDecoder::new(&data[..]), &mut tmp)?;
        tmp.flush()?;
        tmp.persist(self.dir.join(r.file.trim_end_matches(".gz")))?;
        Ok(())
    }

    /// Frees the models that nobody has used for a while; the next use loads them again in a moment.
    pub fn unload_idle(&self, after: Duration) {
        lock(&self.loaded).retain(|_, (m, used)| Arc::strong_count(m) > 1 || used.elapsed() < after);
        let mut lid = lock(&self.lid);
        if lid.as_ref().is_some_and(|(m, used)| Arc::strong_count(m) == 1 && used.elapsed() >= after) {
            *lid = None;
        }
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        if !self.installed().iter().any(|i| i == id) {
            bail!("the model '{id}' is not installed");
        }
        lock(&self.loaded).remove(id);
        std::fs::remove_file(self.dir.join(format!("{id}.tzf")))?;
        Ok(())
    }

    /// The installed model for a language, loaded.
    fn models(&self, lang: &str) -> Result<Arc<Models>> {
        let b = base(lang);
        let installed = self.installed();
        let id = installed
            .iter()
            .filter(|id| id.split('-').any(|l| l == b))
            .max_by_key(|id| (model_for(&b) == Some(id.as_str()), Reverse(id.len())))
            .ok_or_else(|| anyhow!("no model is installed for the language '{lang}' (installed: {})", self.languages().join(", ")))?;
        let mut loaded = lock(&self.loaded);
        if let Some((m, used)) = loaded.get_mut(id) {
            *used = Instant::now();
            return Ok(m.clone());
        }
        let mut m = Models::load_file(self.dir.join(format!("{id}.tzf")), self.dir.join(VAD)).map_err(|e| anyhow!("model {id}: {e}"))?;
        let para = self.dir.join(PARA);
        if para.exists() {
            m.set_para_file(Some(&para)).map_err(|e| anyhow!("{PARA}: {e}"))?;
        }
        m.set_threads(self.threads);
        let m = Arc::new(m);
        loaded.insert(id.clone(), (m.clone(), Instant::now()));
        Ok(m)
    }

    fn lid(&self) -> Result<Arc<lid::Model>> {
        let mut slot = lock(&self.lid);
        if let Some((m, used)) = &mut *slot {
            *used = Instant::now();
            return Ok(m.clone());
        }
        let mut m = lid::Model::from_file(self.dir.join(LID)).map_err(|e| anyhow!("{LID}: {e}"))?;
        m.set_vad(&std::fs::read(self.dir.join(VAD))?).map_err(|e| anyhow!("{VAD}: {e}"))?;
        m.set_threads(self.threads);
        Ok(slot.insert((Arc::new(m), Instant::now())).0.clone())
    }

    /// Which installed language is spoken; None without speech.
    pub fn detect(&self, pcm: &[f32]) -> Result<Option<String>> {
        let langs = self.languages();
        if langs.is_empty() {
            bail!("no speech model is installed");
        }
        if langs.len() == 1 {
            return Ok(langs.into_iter().next());
        }
        let codes: Vec<&str> = langs.iter().map(String::as_str).collect();
        Ok(self.lid()?.detect(&pcm[..pcm.len().min(RATE as usize * 60)], &codes).map(|(l, _)| l))
    }

    /// Only the parts of `pcm` with speech.
    fn speech(&self, pcm: &[f32]) -> Result<Vec<f32>> {
        Ok(self.lid()?.speech(pcm).unwrap_or_default())
    }

    /// The language of the first words of live speech, once it is clear: a second or less is easily taken for
    /// another language, so wait for two, and for five when the answer is not sure.
    fn detect_early(&self, speech: &[f32]) -> Result<Option<String>> {
        let langs = self.languages();
        if let [only] = &langs[..] {
            return Ok(Some(only.clone()));
        }
        let seconds = speech.len() as f32 / RATE as f32;
        if seconds < 2.0 {
            return Ok(None);
        }
        let codes: Vec<&str> = langs.iter().map(String::as_str).collect();
        Ok(self.lid()?.detect(speech, &codes).filter(|(_, p)| *p > 0.8 || seconds > 5.0).map(|(l, _)| l))
    }

    fn detect_or_first(&self, pcm: &[f32]) -> Result<String> {
        match self.detect(pcm)? {
            Some(l) => Ok(l),
            None => self.languages().into_iter().next().ok_or_else(|| anyhow!("no speech model is installed")),
        }
    }

    /// Transcribes a recording. `on_words` gets each finished piece and the position in seconds; returning false stops.
    pub fn transcribe(
        &self,
        audio: impl IntoIterator<Item = Result<Vec<f32>>>,
        opt: &Recognition,
        mut on_words: impl FnMut(&[Word], f32) -> bool,
    ) -> Result<Transcript> {
        let mut audio = audio.into_iter();
        let mut head = Vec::new();
        let lang = if opt.auto() {
            while head.len() < RATE as usize * 60
                && let Some(chunk) = audio.next()
            {
                head.extend(chunk?);
            }
            self.detect_or_first(&head)?
        } else {
            opt.lang.clone()
        };
        let models = self.models(&lang)?;
        let mut t = Transcription::new(&models, &lang, opt.beam.unwrap_or(tinyasr::DEFAULT_BEAM)).map_err(|e| anyhow!(e))?;
        if !opt.vocabulary.is_empty() {
            t.set_context_phrases(&opt.phrases(), VOCABULARY_SCORE);
        }
        let mut out = Transcript { lang: t.lang().to_string(), ..Default::default() };
        let mut samples = 0;
        let mut drain = |t: &mut Transcription, out: &mut Transcript| {
            while let Some(words) = t.next() {
                let from = out.words.len();
                out.words.extend(words.into_iter().map(Word::from));
                if !on_words(&out.words[from..], Transcription::position(t)) {
                    return false;
                }
            }
            true
        };
        for chunk in std::iter::once(Ok(head)).chain(audio) {
            let chunk = chunk?;
            samples += chunk.len();
            t.push(&chunk);
            if !drain(&mut t, &mut out) {
                bail!("stopped");
            }
        }
        t.finish();
        if !drain(&mut t, &mut out) {
            bail!("stopped");
        }
        out.duration = samples as f32 / RATE as f32;
        Ok(out)
    }

    /// Recognizes live audio until `audio` ends. Blocks: run it on its own thread. With automatic language, every
    /// sentence may be in another one of the installed languages (a sentence itself is in one).
    pub fn live(&self, audio: impl IntoIterator<Item = Vec<f32>>, opt: &Recognition, mut on_event: impl FnMut(Live)) -> Result<()> {
        let second = RATE as usize;
        let mut audio = audio.into_iter();
        let auto = opt.auto() && self.languages().len() > 1;
        let mut lang = if opt.auto() { None } else { Some(opt.lang.clone()) };
        // The audio of the open sentence, as long as its language is not settled, and where it starts.
        let (mut open, mut open_at, mut heard): (Vec<f32>, usize, usize) = (Vec::new(), 0, 0);
        while lang.is_none() {
            let Some(chunk) = audio.next() else {
                lang = Some(self.detect_or_first(&open)?);
                break;
            };
            let checks = (heard + chunk.len()) / (second / 2) > heard / (second / 2);
            heard += chunk.len();
            open.extend(chunk);
            if checks {
                let speech = self.speech(&open)?;
                lang = self.detect_early(&speech)?;
                if speech.is_empty() && open.len() > 2 * second {
                    open_at += open.len() - second; // only silence so far
                    open.drain(..open.len() - second);
                }
            }
        }
        let mut lang = lang.unwrap_or_default();
        let mut earlier: Vec<Word> = Vec::new(); // committed by the sessions before this one
        loop {
            let models = self.models(&lang)?;
            let start = Instant::now();
            let options = Options { clock: Some(Box::new(move || start.elapsed().as_secs_f64())), low_cpu: true, ..Default::default() };
            let mut s = Session::new(&models, &lang, options).map_err(|e| anyhow!(e))?;
            if !opt.vocabulary.is_empty() {
                s.set_context_phrases(&opt.phrases(), VOCABULARY_SCORE);
            }
            on_event(Live::Ready { lang: s.lang().to_string() });
            let shift = open_at as f32 / RATE as f32;
            let conv = |w: Vec<tinyasr::Word>| w.into_iter().map(|w| Word::from(tinyasr::Word { start: w.start + shift, end: w.end + shift, ..w })).collect::<Vec<_>>();
            let mut committed: Vec<Word> = Vec::new();
            let mut emit = |events: Vec<Event>, committed: &mut Vec<Word>| {
                for e in events {
                    match e {
                        Event::Commit(words) => {
                            let words = conv(words);
                            committed.extend_from_slice(&words);
                            on_event(Live::Commit { words });
                        }
                        Event::Replace(words) => {
                            *committed = conv(words);
                            on_event(Live::Replace { words: earlier.iter().chain(committed.iter()).cloned().collect() });
                        }
                        Event::Partial { open, tail } => {
                            let mut words = conv(open);
                            words.extend(conv(tail));
                            on_event(Live::Partial { words });
                        }
                        Event::Eou { .. } => {}
                    }
                }
            };
            emit(s.push(&open), &mut committed);
            let mut settled = true;
            let mut next = None;
            for chunk in audio.by_ref() {
                let checks = (heard + chunk.len()) / (second / 2) > heard / (second / 2);
                heard += chunk.len();
                let before = committed.len();
                emit(s.push(&chunk), &mut committed);
                if !auto {
                    continue;
                }
                open.extend(chunk);
                if committed.len() > before {
                    // A sentence ended: the next one starts after its last word.
                    let end = committed.last().map_or(0, |w| (w.end * RATE as f32) as usize).clamp(open_at, open_at + open.len());
                    open.drain(..end - open_at);
                    open_at = end;
                    settled = false;
                } else if settled {
                    // Only its place matters until the sentence ends; that can be a little before the last commit.
                    let keep = open.len().min(20 * second);
                    open_at += open.len() - keep;
                    open.drain(..open.len() - keep);
                }
                if !settled && checks {
                    let speech = self.speech(&open)?;
                    if let Some(l) = self.detect_early(&speech)? {
                        settled = true;
                        if l != lang {
                            next = Some(l);
                            break;
                        }
                    } else if speech.is_empty() && open.len() > 2 * second {
                        open_at += open.len() - second;
                        open.drain(..open.len() - second);
                    }
                }
            }
            match next {
                // The open sentence is heard again, in its own language.
                Some(l) => {
                    earlier.extend(committed);
                    lang = l;
                }
                None => {
                    // The end came before the language of a short last sentence was clear: decide with what there is.
                    if auto && !settled && self.speech(&open)?.len() > second / 2 {
                        let l = self.detect(&open)?;
                        if let Some(l) = l.filter(|l| *l != lang) {
                            earlier.extend(committed);
                            lang = l;
                            continue;
                        }
                    }
                    emit(s.finish(), &mut committed);
                    return Ok(());
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Recognition {
    /// A language code; "" or "auto" detects it.
    pub lang: String,
    pub vocabulary: Vec<String>,
    /// 1 is fastest; None is the default (4).
    pub beam: Option<usize>,
}

impl Recognition {
    fn auto(&self) -> bool {
        self.lang.is_empty() || self.lang.eq_ignore_ascii_case("auto")
    }

    fn phrases(&self) -> Vec<&str> {
        self.vocabulary.iter().map(String::as_str).collect()
    }
}

#[derive(Debug, Default)]
pub struct Transcript {
    pub lang: String,
    pub duration: f32,
    pub words: Vec<Word>,
}

/// What live recognition reports. `Commit` words are final; `Partial` replaces the previous partial; `Replace`
/// replaces everything committed (with paragraphs, at the end).
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Live {
    Ready { lang: String },
    Commit { words: Vec<Word> },
    Replace { words: Vec<Word> },
    Partial { words: Vec<Word> },
}

impl Live {
    pub fn map(self, f: impl Fn(&[Word]) -> Vec<Word>) -> Live {
        match self {
            Live::Commit { words } => Live::Commit { words: f(&words) },
            Live::Replace { words } => Live::Replace { words: f(&words) },
            Live::Partial { words } => Live::Partial { words: f(&words) },
            ready @ Live::Ready { .. } => ready,
        }
    }
}
