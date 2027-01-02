use std::fmt;
use std::io::{self, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::args::{Args, Color};
use crate::output::plain::Layout;

#[derive(Clone, Copy)]
pub(crate) struct Console {
    pub(crate) layout: Layout,
    pub(crate) ci: bool,
    pub(crate) stdout_terminal: bool,
    pub(crate) elapsed: bool,
    stderr_color: bool,
    live: bool,
    diagnostic: bool,
}

struct Streams {
    stdout: bool,
    stderr: bool,
    ci: bool,
    dumb: bool,
    no_color: bool,
    columns: usize,
    stdout_vt: bool,
    stderr_vt: bool,
}

impl Streams {
    fn detect(args: &Args) -> Self {
        let stdout = io::stdout().is_terminal();
        let stderr = io::stderr().is_terminal();
        let ci = nonempty("CI");
        let dumb = std::env::var_os("TERM").is_some_and(|term| term == "dumb");
        let no_color = nonempty("NO_COLOR");
        let human = !ci && !args.machine_output();
        let may_style = match args.color {
            Color::Always => true,
            Color::Auto => !dumb && !no_color,
            Color::Never => false,
        };
        let may_animate =
            stdout && stderr && !dumb && !args.no_progress && !args.quiet && args.verbosity() < 2;
        let probe_vt = human && (may_style || may_animate);
        Self {
            stdout,
            stderr,
            ci,
            dumb,
            no_color,
            stdout_vt: probe_vt && stdout && virtual_terminal(Stream::Stdout),
            stderr_vt: probe_vt && stderr && virtual_terminal(Stream::Stderr),
            columns: if stdout && !ci && !dumb {
                columns()
            } else {
                80
            },
        }
    }
}

enum Stream {
    Stdout,
    Stderr,
}

#[cfg(windows)]
fn virtual_terminal(stream: Stream) -> bool {
    use winapi_util::console::Console;

    let console = match stream {
        Stream::Stdout => Console::stdout(),
        Stream::Stderr => Console::stderr(),
    };
    console
        .and_then(|mut console| console.set_virtual_terminal_processing(true))
        .is_ok()
}

#[cfg(not(windows))]
fn virtual_terminal(_: Stream) -> bool {
    true
}

fn nonempty(key: &str) -> bool {
    std::env::var_os(key).is_some_and(|value| !value.is_empty())
}

fn columns() -> usize {
    #[cfg(unix)]
    if let Ok(size) = rustix::termios::tcgetwinsize(io::stdout())
        && size.ws_col > 0
    {
        return usize::from(size.ws_col).max(16);
    }
    std::env::var("COLUMNS")
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|&value| value > 0)
        .map_or(80, |value| usize::from(value).max(16))
}

impl Console {
    pub(crate) fn detect(args: &Args) -> Self {
        Self::resolve(args, Streams::detect(args))
    }

    fn resolve(args: &Args, streams: Streams) -> Self {
        let json = args.machine_output();
        let color = |tty, vt| {
            !json
                && !streams.ci
                && match args.color {
                    Color::Auto => tty && vt && !streams.dumb && !streams.no_color,
                    Color::Always => !tty || vt,
                    Color::Never => false,
                }
        };
        let interactive = !json && !streams.ci && !streams.dumb && streams.stdout;
        Self {
            layout: Layout::new(streams.columns, color(streams.stdout, streams.stdout_vt))
                .with_quiet(args.quiet),
            ci: streams.ci,
            stdout_terminal: streams.stdout,
            elapsed: interactive && !args.quiet,
            stderr_color: color(streams.stderr, streams.stderr_vt),
            live: interactive
                && streams.stderr
                && streams.stderr_vt
                && !args.no_progress
                && !args.quiet
                && args.verbosity() < 2,
            diagnostic: !json && args.verbosity() == 2,
        }
    }

    pub(crate) fn error(self, detail: impl fmt::Display) {
        let mut out = io::stderr().lock();
        let _ = if self.stderr_color {
            writeln!(out, "\x1b[31mzorki:\x1b[0m {detail}")
        } else {
            writeln!(out, "zorki: {detail}")
        };
    }

    pub(crate) fn start(self, phase: Phase) -> Activity {
        Activity::new(self, phase)
    }

    pub(crate) fn measure<T>(
        self,
        phase: Phase,
        run: impl FnOnce(&mut Activity) -> (T, Option<usize>),
    ) -> (T, Duration) {
        let mut activity = self.start(phase);
        let (result, count) = run(&mut activity);
        (result, activity.finish(count))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Phase {
    Discover,
    ProjectSources,
    ProjectSkills,
    Instructions,
    Scripts,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    OpenBaseline,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    Compare,
    ReadConfiguration,
}

impl Phase {
    fn label(self) -> &'static str {
        match self {
            Self::Discover => "Collect local sources",
            Self::ProjectSources => "Select project inputs",
            Self::ProjectSkills => "Review project Skills",
            Self::Instructions => "Review instructions",
            Self::Scripts => "Inspect package files",
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            Self::OpenBaseline => "Open baseline",
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            Self::Compare => "Compare baseline",
            Self::ReadConfiguration => "Analyze configuration",
        }
    }
}

pub(crate) struct Activity {
    console: Console,
    phase: Phase,
    started: Instant,
    phase_started: Instant,
    live: Option<(Arc<Progress>, JoinHandle<()>)>,
}

impl Activity {
    fn new(console: Console, phase: Phase) -> Self {
        let started = Instant::now();
        let live = if console.live {
            let progress = Arc::new(Progress::new(phase));
            let worker = Arc::clone(&progress);
            thread::Builder::new()
                .name("zorki-progress".into())
                .spawn(move || {
                    worker.animate(started, |frame| draw_progress(frame, &worker.finished))
                })
                .ok()
                .map(|worker| (progress, worker))
        } else {
            None
        };
        Self {
            console,
            phase,
            started,
            phase_started: started,
            live,
        }
    }

    pub(crate) fn advance(&mut self, phase: Phase, count: Option<usize>) {
        self.log(count);
        self.phase = phase;
        self.phase_started = Instant::now();
        if let Some((progress, _)) = &self.live {
            let mut state = progress
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            state.phase = phase;
            state.count = count;
            progress.changed.notify_one();
        }
    }

    fn log(&self, count: Option<usize>) {
        if self.console.diagnostic {
            let mut out = io::stderr().lock();
            let phase = self.phase.label();
            let _ = write!(out, "zorki: {phase}");
            if let Some(count) = count {
                let unit = if count == 1 { "item" } else { "items" };
                let _ = write!(out, " · {count} {unit}");
            }
            if !self.console.ci {
                let _ = write!(out, " · {} ms", self.phase_started.elapsed().as_millis());
            }
            let _ = writeln!(out);
        }
    }

    pub(crate) fn finish(mut self, count: Option<usize>) -> Duration {
        let elapsed = self.started.elapsed();
        self.stop();
        self.log(count);
        elapsed
    }

    fn stop(&mut self) {
        if let Some((progress, worker)) = self.live.take() {
            progress.finish();
            let _ = worker.join();
        }
    }
}

impl Drop for Activity {
    fn drop(&mut self) {
        self.stop();
    }
}

const PROGRESS_DELAY: Duration = Duration::from_millis(300);
const FRAME_INTERVAL: Duration = Duration::from_millis(150);

fn first_frame_wait(elapsed: Duration) -> Option<Duration> {
    PROGRESS_DELAY
        .checked_sub(elapsed)
        .filter(|time| !time.is_zero())
}

struct Progress {
    state: Mutex<ProgressState>,
    changed: Condvar,
    finished: AtomicBool,
}

struct ProgressState {
    phase: Phase,
    count: Option<usize>,
}

impl Progress {
    fn new(phase: Phase) -> Self {
        Self {
            state: Mutex::new(ProgressState { phase, count: None }),
            changed: Condvar::new(),
            finished: AtomicBool::new(false),
        }
    }

    fn finish(&self) {
        // Synchronize notification with the worker's condition-variable wait.
        let _state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.finished.store(true, Ordering::Release);
        self.changed.notify_one();
    }

    fn animate(
        &self,
        start: Instant,
        mut draw: impl FnMut(Option<(char, Phase, Option<usize>)>) -> io::Result<bool>,
    ) {
        let mut visible = false;
        let mut frame = 0;
        while !self.finished.load(Ordering::Acquire) {
            if let Some(wait) = first_frame_wait(start.elapsed()) {
                self.wait(wait);
                continue;
            }

            let symbol = ['-', '\\', '|', '/'][frame];
            let snapshot = {
                let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                (symbol, state.phase, state.count)
            };
            // A delayed worker must observe completion before publishing.
            // Terminal writes can block, so they never hold the phase lock.
            if self.finished.load(Ordering::Acquire) {
                break;
            }
            match draw(Some(snapshot)) {
                Ok(drawn) => visible |= drawn,
                Err(_) => {
                    // A partial terminal write can still leave a visible frame.
                    visible = true;
                    break;
                }
            }
            frame = (frame + 1) % 4;
            self.wait(FRAME_INTERVAL);
        }
        if visible {
            let _ = draw(None);
        }
    }

    fn wait(&self, duration: Duration) {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.finished.load(Ordering::Acquire) {
            drop(self.changed.wait_timeout(state, duration));
        }
    }
}

fn draw_progress(
    frame: Option<(char, Phase, Option<usize>)>,
    finished: &AtomicBool,
) -> io::Result<bool> {
    let mut out = io::stderr().lock();
    if frame.is_some() && finished.load(Ordering::Acquire) {
        return Ok(false);
    }
    write!(out, "\r\x1b[2K")?;
    if let Some((symbol, phase, count)) = frame {
        write!(out, "{symbol} {}", phase.label())?;
        if let Some(count) = count {
            write!(out, " · {count} seen")?;
        }
    }
    out.flush()?;
    Ok(frame.is_some())
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;
    use crate::output::plain::Text;

    #[test]
    fn resolves_streams_independently_and_keeps_ci_plain() {
        let auto = Args::try_parse_from(["zorki"]).unwrap();
        let always = Args::try_parse_from(["zorki", "--color", "always"]).unwrap();
        let streams = |stdout, stderr, ci, no_color| Streams {
            stdout,
            stderr,
            ci,
            no_color,
            dumb: false,
            columns: 60,
            stdout_vt: stdout,
            stderr_vt: stderr,
        };
        let color = |console: Console| {
            let mut bytes = Vec::new();
            Text::new(&mut bytes, console.layout)
                .heading(format_args!("heading"))
                .unwrap();
            bytes.contains(&0x1b)
        };
        let tty_stdout = Console::resolve(&auto, streams(true, false, false, false));
        assert!(color(tty_stdout));
        assert!(!tty_stdout.stderr_color && !tty_stdout.live);
        let tty_stderr = Console::resolve(&auto, streams(false, true, false, false));
        assert!(!color(tty_stderr));
        assert!(tty_stderr.stderr_color && !tty_stderr.live);
        let no_color = Console::resolve(&auto, streams(true, true, false, true));
        assert!(!color(no_color));
        assert!(no_color.live);
        let ci = Console::resolve(&always, streams(true, true, true, false));
        assert!(!color(ci));
        assert!(!ci.stderr_color && !ci.live && !ci.elapsed);
    }

    #[test]
    fn native_console_without_virtual_terminal_processing_stays_plain() {
        let args = Args::try_parse_from(["zorki", "--color", "always"]).unwrap();
        let console = Console::resolve(
            &args,
            Streams {
                stdout: true,
                stderr: true,
                ci: false,
                dumb: false,
                no_color: false,
                columns: 80,
                stdout_vt: false,
                stderr_vt: false,
            },
        );
        let mut bytes = Vec::new();
        Text::new(&mut bytes, console.layout)
            .heading(format_args!("heading"))
            .unwrap();
        assert_eq!(bytes, b"heading\n");
        assert!(!console.live && !console.stderr_color);
    }

    #[test]
    fn a_delayed_worker_never_draws_after_work_finished() {
        let progress = Progress::new(Phase::Instructions);
        {
            let mut state = progress.state.lock().unwrap();
            state.phase = Phase::Scripts;
            state.count = Some(1);
        }
        progress.finish();
        let start = Instant::now() - Duration::from_secs(1);
        progress.animate(start, |_| panic!("finished work must not draw a frame"));
    }

    #[test]
    fn one_stream_without_vt_does_not_disable_the_other() {
        let args = Args::try_parse_from(["zorki", "--color", "always"]).unwrap();
        let console = Console::resolve(
            &args,
            Streams {
                stdout: true,
                stderr: false,
                stdout_vt: true,
                stderr_vt: false,
                ci: false,
                dumb: false,
                no_color: false,
                columns: 80,
            },
        );
        let mut bytes = Vec::new();
        Text::new(&mut bytes, console.layout)
            .heading(format_args!("heading"))
            .unwrap();
        assert!(bytes.contains(&0x1b));
        assert!(!console.live);
    }

    #[test]
    fn drawing_a_frame_does_not_hold_the_phase_lock() {
        let progress = Progress::new(Phase::Instructions);
        let start = Instant::now() - Duration::from_secs(1);
        let mut frames = 0;
        progress.animate(start, |frame| {
            assert!(progress.state.try_lock().is_ok());
            if frame.is_some() {
                frames += 1;
                progress.finish();
            }
            Ok(frame.is_some())
        });
        assert_eq!(frames, 1);
    }

    #[test]
    fn first_frame_wait_uses_the_elapsed_time_from_the_caller() {
        let millis = Duration::from_millis;
        assert_eq!(first_frame_wait(millis(0)), Some(millis(300)));
        assert_eq!(first_frame_wait(millis(299)), Some(millis(1)));
        assert_eq!(first_frame_wait(millis(300)), None);
        assert_eq!(first_frame_wait(millis(900)), None);
    }
}
