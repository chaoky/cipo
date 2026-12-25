use crate::screen::Command;
use std::{
    cell::RefCell,
    collections::VecDeque,
    io::Read,
    rc::Rc,
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::Duration,
};

/// The commands, with what was read ahead of its turn. Shared with the snapshot decoder, which
/// waits for data by itself.
pub(crate) struct Queue {
    receiver: Receiver<Command>,
    /// Commands that arrived while the decoder was waiting for data.
    pub waiting: VecDeque<Command>,
    /// Bytes received but not used yet.
    pub bytes: Vec<u8>,
}

impl Queue {
    pub(crate) fn new(receiver: Receiver<Command>) -> Self {
        Self {
            receiver,
            waiting: VecDeque::new(),
            bytes: vec![],
        }
    }

    /// The next command, or `Timeout` if there is none by then.
    pub(crate) fn next(&mut self, wait: Option<Duration>) -> Result<Command, RecvTimeoutError> {
        if let Some(command) = self.waiting.pop_front() {
            return Ok(command);
        }
        match wait {
            Some(time) => self.receiver.recv_timeout(time),
            None => self
                .receiver
                .recv()
                .map_err(|_| RecvTimeoutError::Disconnected),
        }
    }
}

/// Feeds the decoder. The end of the file means the stream was replaced or stopped.
pub(crate) struct SnapshotReader(pub Rc<RefCell<Queue>>);

impl Read for SnapshotReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let queue = &mut *self.0.borrow_mut();
        while queue.bytes.is_empty() {
            match queue.receiver.recv() {
                Ok(Command::Data(bytes)) => queue.bytes = bytes,
                Ok(end @ (Command::Start { .. } | Command::Stop)) => {
                    queue.waiting.push_back(end);
                    return Ok(0);
                }
                Ok(other) => queue.waiting.push_back(other),
                Err(_) => return Ok(0),
            }
        }
        let n = out.len().min(queue.bytes.len());
        out[..n].copy_from_slice(&queue.bytes[..n]);
        queue.bytes.drain(..n);
        Ok(n)
    }
}
