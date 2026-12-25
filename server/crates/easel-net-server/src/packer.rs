use easel_net::packed::encode_packed;
use easel_net::ServerMessage;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

/// Packs what is there for players who join, while the game goes on. Thousands of objects take longer than
/// a tick.
pub(crate) struct Packer<For> {
    jobs: Sender<(For, Vec<ServerMessage>)>,
    packed: Receiver<(For, Vec<Vec<u8>>)>,
}

impl<For: Send + 'static> Packer<For> {
    /// Its thread ends with it.
    pub fn new() -> Self {
        let (jobs, waiting) = channel::<(For, Vec<ServerMessage>)>();
        let (sender, packed) = channel();
        thread::spawn(move || {
            for (whom, messages) in waiting {
                if sender.send((whom, encode_packed(&messages))).is_err() {
                    return;
                }
            }
        });
        Self { jobs, packed }
    }

    pub fn pack(&self, whom: For, messages: Vec<ServerMessage>) {
        let _ = self.jobs.send((whom, messages));
    }

    /// The next one that is done, in the order they were given.
    pub fn take(&self) -> Option<(For, Vec<Vec<u8>>)> {
        self.packed.try_recv().ok()
    }
}
