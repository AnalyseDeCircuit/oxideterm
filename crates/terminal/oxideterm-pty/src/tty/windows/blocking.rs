// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
//! Code for running a reader/writer on another thread while driving it through `polling`.

use std::io::prelude::*;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::{io, thread};

use piper::{Reader, Writer, pipe};
use polling::os::iocp::{CompletionPacket, PollerIocpExt};
use polling::{Event, PollMode, Poller};

use crate::thread::spawn_named;

struct Registration {
    interest: Mutex<Option<Interest>>,
    end: PipeEnd,
}

#[derive(Copy, Clone)]
enum PipeEnd {
    Reader,
    Writer,
}

struct Interest {
    /// The event to send about completion.
    event: Event,

    /// The poller to send the event to.
    poller: Arc<Poller>,

    /// The mode that we are in.
    mode: PollMode,
}

/// Poll a reader in another thread.
pub struct UnblockedReader<R> {
    /// The event to send about completion.
    interest: Arc<Registration>,

    /// The pipe that we are reading from.
    pipe: Reader,

    /// Is this the first time registering?
    first_register: bool,

    /// A consumed readiness packet or successful read may leave piper without a waker.
    read_rearm_needed: bool,

    /// We logically own the reader, but we don't actually use it.
    _reader: PhantomData<R>,
}

impl<R: Read + Send + 'static> UnblockedReader<R> {
    /// Spawn a new unblocked reader.
    pub fn new(mut source: R, pipe_capacity: usize) -> Self {
        // Create a new pipe.
        let (reader, mut writer) = pipe(pipe_capacity);
        let interest = Arc::new(Registration {
            interest: Mutex::<Option<Interest>>::new(None),
            end: PipeEnd::Reader,
        });

        // Spawn the reader thread.
        spawn_named("alacritty-tty-reader-thread", move || {
            let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
            let mut context = Context::from_waker(&waker);

            loop {
                // Read from the reader into the pipe.
                match writer.poll_fill(&mut context, &mut source) {
                    Poll::Ready(Ok(0)) => {
                        // Either the pipe is closed or the reader is at its EOF.
                        // In any case, we are done.
                        return;
                    },

                    Poll::Ready(Ok(_)) => {
                        // Keep reading.
                        continue;
                    },

                    Poll::Ready(Err(e)) if e.kind() == io::ErrorKind::Interrupted => {
                        // We were interrupted; continue.
                        continue;
                    },

                    Poll::Ready(Err(e)) => {
                        log::error!("error writing to pipe: {}", e);
                        return;
                    },

                    Poll::Pending => {
                        // We are now waiting on the other end to advance. Park the
                        // thread until they do.
                        thread::park();
                    },
                }
            }
        });

        Self {
            interest,
            pipe: reader,
            first_register: true,
            read_rearm_needed: false,
            _reader: PhantomData,
        }
    }

    /// Register interest in the reader.
    pub fn register(&mut self, poller: &Arc<Poller>, event: Event, mode: PollMode) {
        let mut interest = self.interest.interest.lock().unwrap();
        *interest = Some(Interest { event, poller: poller.clone(), mode });

        if matches!(mode, PollMode::Level) {
            self.first_register = false;
            // Poll even on read-interest restoration: an empty pipe may need its waker
            // armed again, or may already be closed. A wake must not hold this mutex.
            drop(interest);
            self.rearm_level_readiness();
            return;
        }

        // Send the event to start off with if we have any data.
        if (!self.pipe.is_empty() && event.readable) || self.first_register {
            self.first_register = false;
            poller.post(CompletionPacket::new(event)).ok();
        }
    }

    /// Deregister interest in the reader.
    pub fn deregister(&self) {
        let mut interest = self.interest.interest.lock().unwrap();
        *interest = None;
    }

    /// Try to read from the reader.
    pub fn try_read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let waker = Waker::from(self.interest.clone());

        let result = self.pipe.poll_drain_bytes(&mut Context::from_waker(&waker), buf);
        // A later actual read returning WouldBlock or EOF supersedes an earlier success.
        self.read_rearm_needed = matches!(result, Poll::Ready(n) if n > 0);
        match result {
            // A live, empty pipe must not make the PTY event loop stop listening for output.
            Poll::Pending => Err(io::ErrorKind::WouldBlock.into()),
            Poll::Ready(n) => Ok(n),
        }
    }

    /// Record a consumed readable packet even if backpressure prevents a read turn.
    pub fn note_readable_event(&mut self) {
        self.read_rearm_needed = true;
    }

    /// Rearm after a bounded read batch that may have stopped before WouldBlock.
    pub fn finish_read_batch(&mut self) {
        if self.read_rearm_needed {
            self.rearm_level_readiness();
        }
    }

    fn rearm_level_readiness(&mut self) {
        let readable = self
            .interest
            .interest
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|interest| {
                interest.event.readable && matches!(interest.mode, PollMode::Level)
            });
        if !readable {
            return;
        }

        // A successful piper read takes its registered waker. Poll again to arm it when
        // empty, or publish one completion for remaining data/EOF after the whole batch.
        let waker = Waker::from(self.interest.clone());
        if self.pipe.poll(&mut Context::from_waker(&waker)).is_ready() {
            self.interest.wake_by_ref();
        }
        self.read_rearm_needed = false;
    }
}

impl<R: Read + Send + 'static> Read for UnblockedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.try_read(buf)
    }
}

/// Poll a writer in another thread.
pub struct UnblockedWriter<W> {
    /// The interest to send about completion.
    interest: Arc<Registration>,

    /// The pipe that we are writing to.
    pipe: Writer,
    failure: Arc<std::sync::OnceLock<io::ErrorKind>>,

    /// We logically own the writer, but we don't actually use it.
    _reader: PhantomData<W>,
}

impl<W: Write + Send + 'static> UnblockedWriter<W> {
    /// Spawn a new unblocked writer.
    pub fn new(mut sink: W, pipe_capacity: usize) -> Self {
        // Create a new pipe.
        let (mut reader, writer) = pipe(pipe_capacity);
        let interest = Arc::new(Registration {
            interest: Mutex::<Option<Interest>>::new(None),
            end: PipeEnd::Writer,
        });

        // Spawn the writer thread.
        let failure = Arc::new(std::sync::OnceLock::new());
        let stopped = failure.clone();
        let wake = interest.clone();
        spawn_named("alacritty-tty-writer-thread", move || {
            let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
            let mut context = Context::from_waker(&waker);

            loop {
                // Write from the pipe into the writer.
                match reader.poll_drain(&mut context, &mut sink) {
                    Poll::Ready(Ok(0)) => {
                        // An idle pipe returns Pending. Zero progress terminates this worker.
                        let _ = stopped.set(io::ErrorKind::BrokenPipe);
                        wake.wake_by_ref();
                        return;
                    }

                    Poll::Ready(Ok(_)) => {
                        // Keep writing.
                        continue;
                    }

                    Poll::Ready(Err(e)) if e.kind() == io::ErrorKind::Interrupted => {
                        // We were interrupted; continue.
                        continue;
                    }

                    Poll::Ready(Err(e)) => {
                        let _ = stopped.set(e.kind());
                        wake.wake_by_ref();
                        return;
                    }

                    Poll::Pending => {
                        // We are now waiting on the other end to advance. Park the
                        // thread until they do.
                        thread::park();
                    }
                }
            }
        });

        Self {
            interest,
            pipe: writer,
            failure,
            _reader: PhantomData,
        }
    }

    /// Register interest in the writer.
    pub fn register(&self, poller: &Arc<Poller>, event: Event, mode: PollMode) {
        let mut interest = self.interest.interest.lock().unwrap();
        *interest = Some(Interest {
            event,
            poller: poller.clone(),
            mode,
        });

        // Send the event to start off with if we have room for data.
        if (self.failure.get().is_some() || !self.pipe.is_full()) && event.writable {
            poller.post(CompletionPacket::new(event)).ok();
        }
    }

    /// Deregister interest in the writer.
    pub fn deregister(&self) {
        let mut interest = self.interest.interest.lock().unwrap();
        *interest = None;
    }

    /// Try to write to the writer.
    pub fn try_write(&mut self, buf: &[u8]) -> usize {
        let waker = Waker::from(self.interest.clone());

        match self.pipe.poll_fill_bytes(&mut Context::from_waker(&waker), buf) {
            Poll::Pending => 0,
            Poll::Ready(n) => n,
        }
    }
}

impl<W: Write + Send + 'static> Write for UnblockedWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if let Some(error) = self.failure.get() {
            return Err((*error).into());
        }
        let written = self.try_write(buf);
        if let Some(error) = self.failure.get() {
            return Err((*error).into());
        }
        if written == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.failure
            .get()
            .map_or(Ok(()), |error| Err((*error).into()))
    }
}

struct ThreadWaker(thread::Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

impl Wake for Registration {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let mut interest_lock = self.interest.lock().unwrap();
        if let Some(interest) = interest_lock.as_ref() {
            // Send the event to the poller.
            let send_event = match self.end {
                PipeEnd::Reader => interest.event.readable,
                PipeEnd::Writer => interest.event.writable,
            };

            if send_event {
                interest.poller.post(CompletionPacket::new(interest.event)).ok();

                // Clear the event if we're in oneshot mode.
                if matches!(interest.mode, PollMode::Oneshot | PollMode::EdgeOneshot) {
                    *interest_lock = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;
    use std::time::{Duration, Instant};

    use polling::Events;

    use super::*;

    fn read_when_ready(
        reader: &mut UnblockedReader<miow::pipe::AnonRead>,
        poller: &Poller,
        buffer: &mut [u8],
    ) -> usize {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut events = Events::with_capacity(NonZeroUsize::new(8).unwrap());
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .expect("timed out waiting for pipe output or EOF");
            events.clear();
            poller.wait(&mut events, Some(remaining)).unwrap();
            if !events.iter().any(|event| event.readable) {
                continue;
            }
            match reader.read(buffer) {
                Ok(count) => return count,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {},
                Err(error) => panic!("pipe read failed: {error}"),
            }
        }
    }

    fn assert_no_readable_event(poller: &Poller) {
        let mut events = Events::with_capacity(NonZeroUsize::new(8).unwrap());
        poller.wait(&mut events, Some(Duration::ZERO)).unwrap();
        assert!(!events.iter().any(|event| event.readable));
    }

    fn wait_until(mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready() {
            assert!(Instant::now() < deadline, "pipe fixture did not become ready");
            thread::yield_now();
        }
    }

    #[test]
    fn reader_level_readiness_survives_bounded_batches_and_eof() {
        let (source, mut output) = miow::pipe::anonymous(0).unwrap();
        let mut reader = UnblockedReader::new(source, 4096);
        let poller = Arc::new(Poller::new().unwrap());
        let mut buffer = [0u8; 1];

        // Establish already-buffered output before registering, so the partial read cannot
        // rely on a second write or another producer wake.
        output.write_all(b"ab").unwrap();
        wait_until(|| reader.pipe.len() >= 2);
        reader.register(&poller, Event::readable(2), PollMode::Level);

        assert_eq!(read_when_ready(&mut reader, &poller, &mut buffer), 1);
        assert_eq!(buffer, [b'a']);
        // Do not post once per chunk; the bounded batch owner provides the boundary.
        assert_no_readable_event(&poller);
        // An empty destination is not a real EOF and must not clear the rearm.
        assert_eq!(reader.read(&mut []).unwrap(), 0);
        reader.finish_read_batch();
        reader.finish_read_batch();
        assert_eq!(read_when_ready(&mut reader, &poller, &mut buffer), 1);
        assert_eq!(buffer, [b'b']);
        assert_no_readable_event(&poller);

        // The last successful read drained the pipe. Future data must wake the reader
        // without an intervening read returning WouldBlock.
        reader.finish_read_batch();
        output.write_all(b"c").unwrap();
        assert_eq!(read_when_ready(&mut reader, &poller, &mut buffer), 1);
        assert_eq!(buffer, [b'c']);
        reader.finish_read_batch();

        // A readable packet skipped during backpressure also consumes the wake. If
        // backpressure recovers in the same batch, no interest change will repost it.
        output.write_all(b"d").unwrap();
        let mut skipped = Events::with_capacity(NonZeroUsize::new(8).unwrap());
        poller.wait(&mut skipped, Some(Duration::from_secs(5))).unwrap();
        assert!(skipped.iter().any(|event| event.readable));
        reader.note_readable_event();
        reader.finish_read_batch();
        assert_eq!(read_when_ready(&mut reader, &poller, &mut buffer), 1);
        assert_eq!(buffer, [b'd']);

        reader.finish_read_batch();
        drop(output);
        assert_eq!(read_when_ready(&mut reader, &poller, &mut buffer), 0);
        reader.finish_read_batch();
        reader.deregister();
    }

    #[test]
    fn reader_level_readiness_survives_pause_and_close() {
        let (source, output) = miow::pipe::anonymous(0).unwrap();
        let mut reader = UnblockedReader::new(source, 4096);
        let poller = Arc::new(Poller::new().unwrap());
        reader.register(&poller, Event::writable(2), PollMode::Level);
        assert_no_readable_event(&poller);

        // EOF can arrive while read interest is paused. Restoring it must observe EOF
        // even if the producer's wake ran while the reader was disabled.
        drop(output);
        wait_until(|| reader.pipe.is_closed());
        reader.register(&poller, Event::readable(2), PollMode::Level);
        let mut buffer = [0u8; 1];
        assert_eq!(read_when_ready(&mut reader, &poller, &mut buffer), 0);
        reader.deregister();

        let (source, mut output) = miow::pipe::anonymous(0).unwrap();
        let mut reader = UnblockedReader::new(source, 4096);
        let poller = Arc::new(Poller::new().unwrap());
        output.write_all(b"xy").unwrap();
        wait_until(|| reader.pipe.len() >= 2);
        reader.register(&poller, Event::readable(2), PollMode::Level);
        assert_eq!(read_when_ready(&mut reader, &poller, &mut buffer), 1);
        assert_eq!(buffer, [b'x']);
        reader.register(&poller, Event::writable(2), PollMode::Level);
        reader.finish_read_batch();
        assert_no_readable_event(&poller);

        drop(output);
        wait_until(|| reader.pipe.is_closed());
        reader.register(&poller, Event::readable(2), PollMode::Level);
        assert_eq!(read_when_ready(&mut reader, &poller, &mut buffer), 1);
        assert_eq!(buffer, [b'y']);
        reader.finish_read_batch();
        assert_eq!(read_when_ready(&mut reader, &poller, &mut buffer), 0);
        reader.deregister();
    }

    #[test]
    fn reader_distinguishes_idle_from_eof_and_wakes_for_later_output() {
        let (source, mut output) = miow::pipe::anonymous(0).unwrap();
        let mut reader = UnblockedReader::new(source, 4096);
        let poller = Arc::new(Poller::new().unwrap());
        reader.register(&poller, Event::readable(2), PollMode::Level);
        let mut buffer = [0u8; 64];

        // No producer output exists yet; returning EOF here disables the PTY read interest.
        assert_eq!(reader.read(&mut buffer).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert_eq!(reader.read(&mut []).unwrap(), 0);

        for expected in [b"first output\n".as_slice(), b"second output\n".as_slice()] {
            output.write_all(expected).unwrap();
            let mut received = Vec::new();
            while received.len() < expected.len() {
                let count = read_when_ready(&mut reader, &poller, &mut buffer);
                assert_ne!(count, 0, "the open producer must not report EOF");
                received.extend_from_slice(&buffer[..count]);
            }
            assert_eq!(received, expected);
            assert_eq!(reader.read(&mut buffer).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        }

        // Closing the real pipe must wake the consumer and preserve the EOF contract.
        drop(output);
        assert_eq!(read_when_ready(&mut reader, &poller, &mut buffer), 0);
        reader.deregister();
    }
}
