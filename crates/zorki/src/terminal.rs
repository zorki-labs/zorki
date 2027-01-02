use std::fmt;
use std::io::{self, IsTerminal, Write};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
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
}

impl Streams {
    fn detect() -> Self {
        let stdout = io::stdout().is_terminal();
        let stderr = io::stderr().is_terminal();
        let ci = nonempty("CI");
        let dumb = std::env::var_os("TERM").is_some_and(|term| term == "dumb");
        Self {
            stdout,
            stderr,
            ci,
            dumb,
            no_color: nonempty("NO_COLOR"),
            columns: if stdout && !ci && !dumb {
                columns()
            } else {
                80
            },
        }
    }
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
        Self::resolve(args, Streams::detect())
    }

    fn resolve(args: &Args, streams: Streams) -> Self {
        let json = args.machine_output();
        let color = |tty| {
            !json
                && !streams.ci
                && match args.color {
                    Color::Auto => tty && !streams.dumb && !streams.no_color,
                    Color::Always => true,
                    Color::Never => false,
                }
        };
        let interactive = !json && !streams.ci && !streams.dumb && streams.stdout;
        Self {
            layout: Layout::new(streams.columns, color(streams.stdout)).with_quiet(args.quiet),
            ci: streams.ci,
            stdout_terminal: streams.stdout,
            elapsed: interactive && !args.quiet,
            stderr_color: color(streams.stderr),
            live: interactive
                && streams.stderr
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
    Instructions,
    Scripts,
    OpenBaseline,
    Compare,
    ReadConfiguration,
}

impl Phase {
    fn label(self) -> &'static str {
        match self {
            Self::Discover => "Collect local sources",
            Self::Instructions => "Review instructions",
            Self::Scripts => "Inspect package files",
            Self::OpenBaseline => "Open baseline",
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
    live: Option<(Sender<(Phase, Option<usize>)>, JoinHandle<()>)>,
}

impl Activity {
    fn new(console: Console, phase: Phase) -> Self {
        let started = Instant::now();
        let live = if console.live {
            let (send, receive) = mpsc::channel();
            thread::Builder::new()
                .name("zorki-progress".into())
                .spawn(move || animate(receive, phase, started))
                .ok()
                .map(|worker| (send, worker))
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
        if let Some((send, _)) = &self.live {
            let _ = send.send((phase, count));
        }
    }

    fn log(&self, count: Option<usize>) {
        if self.console.diagnostic {
            let mut out = io::stderr().lock();
            let phase = self.phase.label();
            let _ = write!(out, "zorki: {phase}");
            if let Some(count) = count {
                let _ = write!(out, " · {count} items");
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
        if let Some((send, worker)) = self.live.take() {
            drop(send);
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

fn animate(receive: Receiver<(Phase, Option<usize>)>, mut phase: Phase, start: Instant) {
    let mut count = None;
    while let Some(wait) = first_frame_wait(start.elapsed()) {
        match receive.recv_timeout(wait) {
            Ok(event) => (phase, count) = event,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => break,
        }
    }
    let frames = ["-", "\\", "|", "/"];
    let mut frame = 0;
    let mut visible = false;
    loop {
        // Work may have ended while the first frame was becoming due.
        match receive.try_recv() {
            Ok(event) => (phase, count) = event,
            Err(TryRecvError::Disconnected) => break,
            Err(TryRecvError::Empty) => (),
        }
        let mut out = io::stderr().lock();
        let result = write!(out, "\r\x1b[2K{} {}", frames[frame], phase.label())
            .and_then(|()| match count {
                Some(count) => write!(out, " · {count} seen"),
                None => Ok(()),
            })
            .and_then(|()| out.flush());
        visible = true;
        drop(out);
        if result.is_err() {
            break;
        }
        frame = (frame + 1) % frames.len();
        match receive.recv_timeout(FRAME_INTERVAL) {
            Ok(event) => (phase, count) = event,
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if visible {
        let mut out = io::stderr().lock();
        let _ = write!(out, "\r\x1b[2K").and_then(|()| out.flush());
    }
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
    fn first_frame_wait_uses_the_elapsed_time_from_the_caller() {
        let millis = Duration::from_millis;
        assert_eq!(first_frame_wait(millis(0)), Some(millis(300)));
        assert_eq!(first_frame_wait(millis(299)), Some(millis(1)));
        assert_eq!(first_frame_wait(millis(300)), None);
        assert_eq!(first_frame_wait(millis(900)), None);
    }
}
