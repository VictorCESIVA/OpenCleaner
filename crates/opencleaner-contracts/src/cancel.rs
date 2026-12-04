//! Cancellation and progress primitives used across the async pipeline.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// Simple cooperative cancellation token, equivalent to C#'s
/// `CancellationToken`. Cloneable and `Send + Sync`.
#[derive(Clone, Debug, Default)]
pub struct CancellationToken {
    flag: Arc<AtomicBool>,
}

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    /// Returns `Err(Cancelled)` when the token has been signalled.
    pub fn throw_if_cancelled(&self) -> Result<(), Cancelled> {
        if self.is_cancelled() {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Error returned by [`CancellationToken::throw_if_cancelled`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("operation cancelled")]
pub struct Cancelled;

/// Callback used to report scan/clean progress in the range 0.0 ..= 1.0.
pub type ProgressFn = Arc<dyn Fn(f64) + Send + Sync>;

/// Helper to build a progress callback from a closure.
pub fn progress<F: Fn(f64) + Send + Sync + 'static>(f: F) -> ProgressFn {
    Arc::new(f)
}

/// No-op progress callback.
pub fn no_progress() -> ProgressFn {
    Arc::new(|_| {})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_propagates_to_clones() {
        let a = CancellationToken::new();
        let b = a.clone();
        assert!(a.throw_if_cancelled().is_ok());
        b.cancel();
        assert_eq!(a.throw_if_cancelled(), Err(Cancelled));
    }
}
