//! Real speech through real models. Needs HARFNEVIS_TEST_MODELS (a folder of unpacked models) and
//! HARFNEVIS_TEST_AUDIO (a folder of recordings of the same sentence in several formats); skipped without them.

use harfnevis::audio::AudioReader;
use harfnevis::engine::{Engine, Live, Recognition};
use harfnevis::text::{join_words, search_key};

fn setup() -> Option<(Engine, Vec<std::path::PathBuf>)> {
    let models = std::env::var_os("HARFNEVIS_TEST_MODELS")?;
    let audio = std::env::var_os("HARFNEVIS_TEST_AUDIO")?;
    let mut files: Vec<_> = std::fs::read_dir(audio).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    Some((Engine::new(models.into(), None).unwrap(), files))
}

#[test]
fn every_format_gives_the_same_text() {
    let Some((engine, files)) = setup() else { return };
    let mut texts = Vec::new();
    for f in &files {
        let t = engine.transcribe(AudioReader::open_path(f).unwrap(), &Recognition::default(), |_, _| true).unwrap();
        println!("{} [{}] {:.2}s {}", f.display(), t.lang, t.duration, join_words(&t.words));
        texts.push(search_key(&join_words(&t.words)));
    }
    assert!(!texts[0].is_empty());
    assert!(texts.iter().all(|t| *t == texts[0]));
}

/// Persian, then English, then Persian again, with a pause after each. Needs HARFNEVIS_TEST_ENGLISH, a recording.
#[test]
fn every_sentence_in_its_language() {
    let (Some((engine, files)), Some(english)) = (setup(), std::env::var_os("HARFNEVIS_TEST_ENGLISH")) else { return };
    let read = |p: &std::path::Path| AudioReader::open_path(p).unwrap().flat_map(|c| c.unwrap()).chain(vec![0.0; 24_000]).collect::<Vec<f32>>();
    let (fa, en) = (read(&files[0]), read(english.as_ref()));
    let all = [&fa[..], &en, &fa].concat();
    let (mut words, mut langs) = (Vec::new(), Vec::new());
    engine
        .live(all.chunks(1600).map(<[f32]>::to_vec), &Recognition::default(), |e| match e {
            Live::Ready { lang } => langs.push(lang),
            Live::Commit { words: w } => words.extend(w),
            Live::Replace { words: w } => words = w,
            Live::Partial { .. } => {}
        })
        .unwrap();
    println!("{langs:?} {}", join_words(&words));
    assert_eq!(langs, ["fa", "en", "fa"]);
    assert!(words.is_sorted_by(|a, b| a.start <= b.start + 0.5));
    let alone = |lang: &str, pcm: &[f32]| {
        let opt = Recognition { lang: lang.into(), ..Default::default() };
        search_key(&join_words(&engine.transcribe([Ok(pcm.to_vec())], &opt, |_, _| true).unwrap().words))
    };
    let (got, fa, en) = (search_key(&join_words(&words)), alone("fa", &fa), alone("en", &en));
    assert_eq!(got, format!("{fa} {en} {fa}"));
}

/// However long the silence before the first word, the language must come out right.
#[test]
fn live_language_after_silence() {
    let Some((engine, files)) = setup() else { return };
    let whole: Vec<f32> = AudioReader::open_path(&files[0]).unwrap().flat_map(|c| c.unwrap()).collect();
    for step in 0..6 {
        // The recording starts with 2.9 s of silence.
        let pcm = &whole[step * 8000..step * 8000 + 10 * 16_000];
        let mut lang = String::new();
        engine
            .live(pcm.chunks(1600).map(<[f32]>::to_vec), &Recognition::default(), |e| {
                if let Live::Ready { lang: l } = e {
                    lang = l;
                }
            })
            .unwrap();
        assert_eq!(lang, "fa", "starting at {} s", step as f32 * 0.5);
    }
}

#[test]
fn live_agrees_with_the_file() {
    let Some((engine, files)) = setup() else { return };
    let whole: Vec<f32> = AudioReader::open_path(&files[0]).unwrap().flat_map(|c| c.unwrap()).collect();
    let mut words = Vec::new();
    let mut partials = 0;
    engine
        .live(whole.chunks(1600).map(<[f32]>::to_vec), &Recognition::default(), |e| match e {
            Live::Ready { lang } => assert_eq!(lang, "fa"),
            Live::Commit { words: w } => words.extend(w),
            Live::Replace { words: w } => words = w,
            Live::Partial { .. } => partials += 1,
        })
        .unwrap();
    let file = engine.transcribe([Ok(whole.clone())], &Recognition::default(), |_, _| true).unwrap();
    assert!(partials > 0);
    assert_eq!(search_key(&join_words(&words)), search_key(&join_words(&file.words)));
}
