use std::io::{IsTerminal, Write};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use harfnevis::app::{App, default_data_dir};
use harfnevis::audio::{AudioReader, known_extension, result_path};
use harfnevis::engine::{available, model_named};
use harfnevis::server::{self, Config};
use harfnevis::text::{export, segments};

/// Private, offline speech to text.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Where models, settings and the archive are kept
    #[arg(long, env = "HARFNEVIS_DATA", global = true)]
    data: Option<PathBuf>,
    /// CPU threads for recognition [default: up to 2]
    #[arg(long, env = "HARFNEVIS_THREADS", global = true)]
    threads: Option<usize>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the web app and the OpenAI-compatible API
    Serve {
        #[arg(long, env = "HARFNEVIS_HOST", default_value = "127.0.0.1")]
        host: IpAddr,
        #[arg(long, env = "HARFNEVIS_PORT", default_value_t = 8178)]
        port: u16,
        /// Key that callers must give; required to listen on anything but this computer
        #[arg(long, env = "HARFNEVIS_KEY", hide_env_values = true)]
        key: Option<String>,
        /// Download the model for this language first if it is missing (repeatable)
        #[arg(long, env = "HARFNEVIS_INSTALL", value_delimiter = ',')]
        install: Vec<String>,
    },
    /// Write the text of recordings, or of all recordings in folders
    Transcribe {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// Language code; detected when not given
        #[arg(short, long, default_value = "auto")]
        lang: String,
        /// txt, srt, vtt, json (repeatable). Files are written next to the recordings
        #[arg(short, long, value_delimiter = ',')]
        format: Vec<String>,
        /// Put the results into this folder instead
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Also look into subfolders
        #[arg(short, long)]
        recursive: bool,
        /// Replace results that exist
        #[arg(long)]
        overwrite: bool,
    },
    /// List, install or remove language models
    Models {
        #[command(subcommand)]
        action: Option<Models>,
    },
}

#[derive(Subcommand)]
enum Models {
    /// Install the model for a language ("de") or by its id ("fr-de")
    Add { name: String },
    /// Remove an installed model by its id
    Remove { id: String },
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let app = App::open(cli.data.unwrap_or_else(default_data_dir), cli.threads)?;
    match cli.command {
        Command::Serve { host, port, key, install } => serve(app, SocketAddr::new(host, port), key.filter(|k| !k.is_empty()), &install),
        Command::Transcribe { paths, lang, format, out, recursive, overwrite } => transcribe(&app, &paths, &lang, &format, out.as_deref(), recursive, overwrite),
        Command::Models { action: Some(Models::Add { name }) } => install(&app, &name),
        Command::Models { action: Some(Models::Remove { id }) } => app.engine.remove(&id),
        Command::Models { action: None } => {
            let installed = app.engine.installed();
            for (id, size) in available() {
                println!("{} {id:<20} {:>3} MB", if installed.iter().any(|i| i == id) { "*" } else { " " }, size / 1_000_000);
            }
            println!("\n* installed. Add one with: harfnevis models add <language>");
            Ok(())
        }
    }
}

fn install(app: &App, name: &str) -> Result<()> {
    let id = model_named(name).with_context(|| format!("there is no model for '{name}'"))?;
    let show = std::io::stderr().is_terminal();
    app.engine.install(id, |done, total| {
        if show {
            eprint!("\r{id}: {}%", done * 100 / total.max(1));
        }
    })?;
    eprintln!("\r{id}: installed");
    Ok(())
}

#[tokio::main]
async fn serve(app: Arc<App>, addr: SocketAddr, key: Option<String>, languages: &[String]) -> Result<()> {
    server::check(addr, key.as_deref())?;
    let listener = server::bind(addr).await?;
    let addr = listener.local_addr()?;
    let have = app.engine.languages();
    for l in languages.iter().filter(|l| !have.contains(l)) {
        app.install_model(model_named(l).with_context(|| format!("there is no model for '{l}'"))?);
    }
    app.start()?;
    println!("Harfnevis {}\n  web app:     http://{addr}\n  OpenAI base: http://{addr}/v1", env!("CARGO_PKG_VERSION"));
    if !app.engine.ready() && languages.is_empty() {
        println!("  no model yet: choose one in the web app, or run: harfnevis models add fa");
    }
    let stop = async {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            if let Ok(mut term) = signal(SignalKind::terminate()) {
                tokio::select! { _ = term.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
                return;
            }
        }
        let _ = tokio::signal::ctrl_c().await;
    };
    // Open pages keep their event stream open: do not wait for them.
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::select! {
        r = server::serve(listener, app, Config { addr, key, microphone: None }, async { let _ = rx.await; }) => r,
        _ = stop => {
            let _ = tx.send(());
            Ok(())
        }
    }
}

fn recordings(path: &Path, recursive: bool, out: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(path).with_context(|| format!("cannot open {}", path.display()))?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let (p, kind) = (e.path(), e.file_type()?);
        if kind.is_dir() && recursive {
            recordings(&p, true, out)?;
        } else if kind.is_file() && p.to_str().and_then(known_extension).is_some() {
            out.push(p);
        }
    }
    Ok(())
}

fn transcribe(app: &App, paths: &[PathBuf], lang: &str, formats: &[String], out: Option<&Path>, recursive: bool, overwrite: bool) -> Result<()> {
    if let Some(f) = formats.iter().find(|f| export(&[], f).is_none()) {
        bail!("unknown format '{f}': use txt, srt, vtt or json");
    }
    if !app.engine.ready() {
        install(app, if lang == "auto" { "en" } else { lang })?;
    }
    let mut files = Vec::new();
    for p in paths {
        if p.is_dir() { recordings(p, recursive, &mut files)? } else { files.push(p.clone()) }
    }
    // One recording without a chosen format: just show the text.
    let print = formats.is_empty() && out.is_none();
    let formats: &[String] = if formats.is_empty() { &["txt".to_string()] } else { formats };
    if let Some(dir) = out {
        std::fs::create_dir_all(dir)?;
    }
    let opt = app.recognition(lang);
    let mut failed = 0;
    for f in &files {
        let target = |format: &str| {
            let path = result_path(f, format);
            match (out, path.file_name()) {
                (Some(dir), Some(name)) => dir.join(name),
                _ => path,
            }
        };
        if !print && !overwrite && formats.iter().all(|x| target(x).exists()) {
            eprintln!("{}: done before", f.display());
            continue;
        }
        let r = AudioReader::open_path(f).and_then(|a| app.engine.transcribe(a, &opt, |_, _| true));
        match r {
            Ok(t) => {
                let segs = segments(&t.words);
                for x in formats {
                    let text = export(&segs, x).unwrap_or_default();
                    if print {
                        std::io::stdout().write_all(text.as_bytes())?;
                    } else {
                        let path = target(x);
                        std::fs::write(&path, text).with_context(|| format!("cannot write {}", path.display()))?;
                        eprintln!("{}", path.display());
                    }
                }
            }
            Err(e) => {
                failed += 1;
                eprintln!("{}: {e:#}", f.display());
            }
        }
    }
    if failed > 0 {
        bail!("{failed} of {} recordings failed", files.len());
    }
    Ok(())
}
