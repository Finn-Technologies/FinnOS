//! Keep at most one passive hardware query in flight per visible panel.
use std::{
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    time::{Duration, Instant},
};

// Follow FinnDesktopServices. The existing window clock drives the checks.
// The worker sleeps on its request channel, never on a private timer.
const INTERVAL: Duration = Duration::from_secs(3);
type Request<T> = (fn() -> T, Sender<T>);

pub struct Sampler<T> {
    due: Option<Instant>,
    worker: Option<Sender<Request<T>>>,
    pending: Option<Receiver<T>>,
}

impl<T> Default for Sampler<T> {
    fn default() -> Self {
        Self {
            due: None,
            worker: None,
            pending: None,
        }
    }
}

impl<T: Send + 'static> Sampler<T> {
    #[cfg(any(feature = "sdk-preferences", test))]
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn poll(
        &mut self,
        read: Option<fn() -> T>,
        now: Instant,
    ) -> Option<Result<T, TryRecvError>> {
        let Some(read) = read else {
            // Leaving the page or starting an explicit operation retires
            // the worker. A late reply cannot reach the next visit.
            *self = Self::default();
            return None;
        };
        if let Some(rx) = &self.pending {
            let result = rx.try_recv();
            match result {
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => self.worker = None,
                Ok(_) => {}
            }
            self.pending = None;
            return Some(result);
        }
        if now < *self.due.get_or_insert(now + INTERVAL) {
            return None;
        }
        self.due = Some(now + INTERVAL);
        let worker = self.worker.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<Request<T>>();
            // A failed spawn or send drops the reply sender. The next
            // check reports the interruption and allows a fresh worker.
            let _ = std::thread::Builder::new().spawn(move || {
                while let Ok((read, reply)) = rx.recv() {
                    if reply.send(read()).is_err() {
                        break;
                    }
                }
            });
            tx
        });
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let _ = worker.send((read, tx));
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::{self, ThreadId};

    fn identity() -> ThreadId {
        thread::current().id()
    }

    fn finish(sampler: &mut Sampler<ThreadId>, now: Instant) -> ThreadId {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(result) = sampler.poll(Some(identity), now) {
                return result.unwrap();
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
    }

    #[test]
    fn reuse_one_worker_while_visible_without_catching_up_after_a_pause() {
        let mut sampler = Sampler::<ThreadId>::default();
        let start = Instant::now();
        assert!(sampler.poll(Some(identity), start).is_none());
        assert!(sampler.poll(Some(identity), start + INTERVAL / 2).is_none());
        assert!(sampler.worker.is_none());
        let first = finish(&mut sampler, start + INTERVAL);
        assert_ne!(first, identity());
        assert!(!sampler.pending());
        let later = start + INTERVAL * 20;
        assert_eq!(finish(&mut sampler, later), first);
        assert!(sampler.poll(Some(identity), later).is_none());
        assert!(!sampler.pending());
        assert!(sampler.poll(None, later).is_none());
        assert!(sampler.worker.is_none());
        assert!(sampler.poll(Some(identity), later).is_none());
        assert_ne!(finish(&mut sampler, later + INTERVAL), first);
    }

    #[test]
    fn retire_a_late_read_and_recover_from_a_disconnected_worker() {
        let mut sampler = Sampler::<ThreadId>::default();
        let now = Instant::now();
        let (tx, rx) = mpsc::channel();
        sampler.pending = Some(rx);
        assert!(sampler.poll(Some(identity), now).is_none());
        assert!(sampler.poll(None, now).is_none());
        assert!(tx.send(identity()).is_err());
        assert!(sampler.poll(Some(identity), now).is_none());
        let first = finish(&mut sampler, now + INTERVAL);
        let (tx, rx) = mpsc::channel();
        sampler.pending = Some(rx);
        drop(tx);
        assert_eq!(
            sampler.poll(Some(identity), now + INTERVAL),
            Some(Err(TryRecvError::Disconnected))
        );
        assert!(sampler.worker.is_none());
        assert_ne!(finish(&mut sampler, now + INTERVAL * 2), first);
    }
}
