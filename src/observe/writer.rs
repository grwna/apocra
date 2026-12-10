//! A sink that writes log lines from its own thread.
//!
//! The thread matters. Selecting text in a Windows console pauses anything
//! writing to it, and that must not freeze the UI or hold up auto-lock.

use super::{Event, Sink, format};
use std::io::Write;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

/// A destination for log lines.
pub struct Output {
    pub writer: Box<dyn Write + Send>,
    /// Whether it understands ANSI colour codes.
    pub color: bool,
}

enum Message {
    Event(Duration, Event),
    Flush(Sender<()>),
}

pub struct BackgroundWriter {
    messages: Sender<Message>,
    started: Instant,
}

impl BackgroundWriter {
    /// Writes `banner`, then every recorded event, to all `outputs`.
    pub fn new(mut outputs: Vec<Output>, banner: String) -> Self {
        let (messages, inbox) = channel();
        std::thread::spawn(move || {
            write_all(&mut outputs, |_| banner.clone());
            for message in inbox {
                match message {
                    Message::Event(elapsed, event) => {
                        write_all(&mut outputs, |color| format::line(elapsed, &event, color));
                    }
                    Message::Flush(done) => {
                        let _ = done.send(());
                    }
                }
            }
        });
        Self {
            messages,
            started: Instant::now(),
        }
    }
}

/// A failing output, such as a closed console, must not affect the others.
fn write_all(outputs: &mut [Output], render: impl Fn(bool) -> String) {
    for output in outputs {
        let _ = output.writer.write_all(render(output.color).as_bytes());
        let _ = output.writer.flush();
    }
}

impl Sink for BackgroundWriter {
    fn record(&self, event: &Event) {
        let _ = self
            .messages
            .send(Message::Event(self.started.elapsed(), event.clone()));
    }

    /// Time-limited: a console paused by a text selection must not block exit.
    fn flush(&self) {
        let (done, wait) = channel();
        if self.messages.send(Message::Flush(done)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Always fails, like a console that has gone away.
    struct Broken;

    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }

    #[test]
    fn writes_banner_then_events_to_every_output_after_flush() {
        let (a, b) = (Shared::default(), Shared::default());
        let sink = BackgroundWriter::new(
            vec![
                Output {
                    writer: Box::new(Broken),
                    color: false,
                },
                Output {
                    writer: Box::new(a.clone()),
                    color: true,
                },
                Output {
                    writer: Box::new(b.clone()),
                    color: false,
                },
            ],
            "banner\n".to_owned(),
        );
        sink.record(&Event::VaultCreated);
        sink.flush();

        let colored = String::from_utf8(a.0.lock().unwrap().clone()).unwrap();
        let plain = String::from_utf8(b.0.lock().unwrap().clone()).unwrap();
        assert!(colored.starts_with("banner\n") && colored.contains('\x1b'));
        assert!(plain.starts_with("banner\n") && !plain.contains('\x1b'));
        assert!(plain.contains("vault created"));
    }

    /// An output that never returns stands in for a paused console.
    struct Stuck;

    impl Write for Stuck {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            std::thread::park();
            Ok(0)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_stuck_output_never_blocks_the_caller() {
        let sink = BackgroundWriter::new(
            vec![Output {
                writer: Box::new(Stuck),
                color: false,
            }],
            "x".to_owned(),
        );
        let started = Instant::now();
        for _ in 0..1000 {
            sink.record(&Event::VaultCreated);
        }
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "record blocked"
        );
        sink.flush();
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "flush must time out"
        );
    }
}
