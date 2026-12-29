//! Port of Sources/UntypeCore/SignalShutdownWaiter.swift

use tokio::signal::unix::{SignalKind, signal};

pub enum SignalShutdownWaiter {}

impl SignalShutdownWaiter {
    /// Waits for SIGINT or SIGTERM and says which came: `"signal-int"` or
    /// `"signal-term"`.
    ///
    /// Swift ignores both signals (`SIG_IGN`) and reads them through
    /// dispatch sources. tokio installs its own handler for each signal the
    /// first time it is asked to listen, and that handler stays for the life
    /// of the process, so in both versions neither signal ends the process
    /// by default from this call on.
    ///
    /// PORT-NOTE: when the listeners cannot be installed (no signal driver
    /// in the runtime) the future never resolves, as a dispatch source that
    /// never fires would not.
    pub async fn wait_for_termination_signal() -> String {
        let (Ok(mut interrupt), Ok(mut terminate)) = (signal(SignalKind::interrupt()), signal(SignalKind::terminate()))
        else {
            return std::future::pending().await;
        };
        tokio::select! {
            _ = interrupt.recv() => "signal-int".to_string(),
            _ = terminate.recv() => "signal-term".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sigterm_ends_the_wait_with_its_reason() {
        let waiter = tokio::spawn(SignalShutdownWaiter::wait_for_termination_signal());
        // Let the listeners be installed before the signal is raised.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        // SAFETY: raising a signal this process listens for.
        unsafe { libc::raise(libc::SIGTERM) };
        let reason = tokio::time::timeout(std::time::Duration::from_secs(5), waiter).await.unwrap().unwrap();
        assert_eq!(reason, "signal-term");
    }
}
