//! Runs blocking work on a background thread and reports over a channel.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel, sync_channel};
use std::thread;
use std::time::Duration;

use super::CancelToken;
use crate::errors::{Error, Result};

pub enum JobEvent<P, R> {
    Progress(P),
    /// Always the last event.
    Finished(Result<R>),
}

/// A running background operation. Dropping it cancels the operation.
pub struct Job<P, R> {
    pub events: Receiver<JobEvent<P, R>>,
    pub cancel: CancelToken,
}

impl<P, R> Drop for Job<P, R> {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// Starts `work`. While it runs, `snapshot(live)` is sent about ten times a
/// second; snapshots are dropped when the receiver is behind.
pub fn spawn<L, P, R>(
    live: Arc<L>,
    snapshot: impl Fn(&L) -> P + Send + 'static,
    work: impl FnOnce(&CancelToken, &L) -> Result<R> + Send + 'static,
) -> Job<P, R>
where
    L: Send + Sync + 'static,
    P: Send + 'static,
    R: Send + 'static,
{
    let cancel = CancelToken::new();
    let (events_tx, events) = sync_channel(4);
    let (result_tx, result_rx) = channel();
    thread::spawn({
        let (cancel, live) = (cancel.clone(), live.clone());
        move || {
            let _ = result_tx.send(work(&cancel, &live));
        }
    });
    thread::spawn(move || {
        let result = loop {
            match result_rx.recv_timeout(PROGRESS_INTERVAL) {
                Ok(result) => break result,
                Err(RecvTimeoutError::Timeout) => {
                    let _ = events_tx.try_send(JobEvent::Progress(snapshot(&live)));
                }
                // The worker panicked before sending a result.
                Err(RecvTimeoutError::Disconnected) => {
                    break Err(Error::Internal("the worker thread crashed".into()));
                }
            }
        };
        let _ = events_tx.send(JobEvent::Finished(result));
    });
    Job { events, cancel }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_panic_becomes_an_error() {
        let job = spawn(
            Arc::new(()),
            |_| (),
            |_, _| -> Result<()> { panic!("boom") },
        );
        let last = job.events.iter().last();
        assert!(matches!(
            last,
            Some(JobEvent::Finished(Err(Error::Internal(_))))
        ));
    }

    #[test]
    fn dropping_a_job_cancels_it() {
        let job = spawn(Arc::new(()), |_| (), |_, _| Ok(()));
        let token = job.cancel.clone();
        drop(job);
        assert!(token.is_cancelled());
    }
}
