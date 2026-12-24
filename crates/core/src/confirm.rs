//! Pending approvals that only a human can give.
//!
//! The MCP server is driven by an AI client. When a command is classified as
//! "needs confirmation", that confirmation must come from the user of this
//! application — a `confirm=true` flag supplied by the very client issuing the
//! command would not be a confirmation at all. The server registers the
//! request here, asks the UI to show it, and waits for [`Confirmations::answer`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::oneshot;

/// How long a request waits for the user before the command is refused.
pub const CONFIRM_TIMEOUT: Duration = Duration::from_secs(120);

/// Requests awaiting the user's decision, keyed by id.
#[derive(Clone, Default)]
pub struct Confirmations {
    inner: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
}

impl Confirmations {
    /// Register a request and return the receiver that yields the user's
    /// answer. A dropped receiver (caller went away) counts as "not given".
    pub fn open(&self, id: String) -> oneshot::Receiver<bool> {
        let (tx, rx) = oneshot::channel();
        // A repeated id replaces the older request, whose waiter then fails.
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id, tx);
        rx
    }

    /// Deliver the user's decision. Returns `false` for an unknown or already
    /// settled id, so a stale answer can never approve a later request.
    pub fn answer(&self, id: &str, approved: bool) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(id)
            .is_some_and(|tx| tx.send(approved).is_ok())
    }

    /// Withdraw a request without an answer (its waiter fails).
    pub fn cancel(&self, id: &str) {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(id);
    }

    /// Withdraw every pending request (used when the service stops).
    pub fn cancel_all(&self) {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }

    /// Number of requests currently waiting.
    pub fn pending(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn answer_reaches_the_waiter() {
        let c = Confirmations::default();
        let rx = c.open("req-1".into());
        assert!(c.answer("req-1", true));
        assert_eq!(rx.await, Ok(true));
        assert_eq!(c.pending(), 0);
    }

    #[tokio::test]
    async fn refusal_and_stale_answers() {
        let c = Confirmations::default();
        let rx = c.open("req-1".into());
        assert!(c.answer("req-1", false));
        assert_eq!(rx.await, Ok(false));
        // The same id cannot be answered twice.
        assert!(!c.answer("req-1", true));
        assert!(!c.answer("unknown", true));
    }

    #[tokio::test]
    async fn cancelled_requests_fail_instead_of_approving() {
        let c = Confirmations::default();
        let rx = c.open("req-1".into());
        c.cancel("req-1");
        assert!(rx.await.is_err());
    }

    #[tokio::test]
    async fn stopping_the_service_fails_every_pending_request() {
        let c = Confirmations::default();
        let a = c.open("a".into());
        let b = c.open("b".into());
        assert_eq!(c.pending(), 2);
        c.cancel_all();
        assert_eq!(c.pending(), 0);
        assert!(a.await.is_err());
        assert!(b.await.is_err());
    }

    #[tokio::test]
    async fn reusing_an_id_settles_the_older_request() {
        let c = Confirmations::default();
        let older = c.open("req-1".into());
        let newer = c.open("req-1".into());
        assert!(older.await.is_err());
        assert!(c.answer("req-1", true));
        assert_eq!(newer.await, Ok(true));
    }
}
