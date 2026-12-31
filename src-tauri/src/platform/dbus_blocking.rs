//! Runs blocking `zbus` calls on a plain OS thread.
//!
//! `zbus`'s blocking API executes futures on its own global Tokio runtime via
//! `Runtime::block_on`. Calling that from a thread that already has a Tokio
//! runtime context entered (Tauri's async command workers, `spawn_blocking`
//! threads, background tasks) panics with:
//!
//! `Cannot start a runtime from within a runtime`
//!
//! Dispatching each blocking D-Bus operation to a fresh `std::thread` keeps the
//! call outside any Tokio runtime context, so it is safe from sync commands,
//! async commands, and blocking pool threads alike.

use std::sync::mpsc;

pub(crate) fn run<F, T>(label: &str, operation: F) -> Result<T, String>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name(format!("aegis-{label}"))
        .spawn(move || {
            let _ = tx.send(operation());
        })
        .map_err(|e| format!("Failed to start blocking D-Bus worker ({label}): {e}"))?;
    rx.recv()
        .map_err(|_| format!("Blocking D-Bus worker ({label}) disconnected unexpectedly."))
}

#[cfg(test)]
mod tests {
    use super::run;

    #[test]
    fn runs_outside_tokio_runtime_context() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        runtime.block_on(async {
            let inside_plain = tokio::task::spawn_blocking(|| {
                crate::platform::dbus_blocking::run("test-bridge", || {
                    tokio::runtime::Handle::try_current().is_ok()
                })
                .expect("bridge run")
            })
            .await
            .expect("spawn_blocking");
            assert!(
                !inside_plain,
                "D-Bus bridge closure must run outside any Tokio runtime context"
            );
        });
        let direct = tokio::runtime::Handle::try_current().is_ok();
        assert!(!direct);
        let value = run("test-direct", || 40 + 2).expect("bridge run");
        assert_eq!(value, 42);
    }
}
