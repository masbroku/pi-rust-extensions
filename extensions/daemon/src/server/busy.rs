//! Work that a handover waits for: requests being answered, connections being set up, and stops.
//! New work that can wait, such as timers, waits while a handover drains.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

#[derive(Clone, Copy, Default, Debug)]
struct Count {
    draining: bool,
    work: usize,
}

pub struct Busy {
    state: watch::Sender<Count>,
}

/// Counted work; dropping it ends the work.
#[must_use]
pub struct Hold(Arc<Busy>);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.state.send_modify(|count| count.work -= 1);
    }
}

impl Busy {
    pub fn new() -> Arc<Busy> {
        Arc::new(Busy {
            state: watch::Sender::new(Count::default()),
        })
    }

    /// Counts work that started already, also while a handover drains.
    pub fn hold(self: &Arc<Self>) -> Hold {
        self.state.send_modify(|count| count.work += 1);
        Hold(self.clone())
    }

    /// Waits until no handover drains, then counts new work.
    pub async fn work(self: &Arc<Self>) -> Hold {
        let mut changes = self.state.subscribe();
        loop {
            let _ = changes.wait_for(|count| !count.draining).await;
            let counted = self.state.send_if_modified(|count| {
                if count.draining {
                    return false;
                }
                count.work += 1;
                true
            });
            if counted {
                return Hold(self.clone());
            }
        }
    }

    pub fn draining(&self) -> bool {
        self.state.borrow().draining
    }

    /// Resolves once a handover drains.
    pub async fn until_draining(&self) {
        let mut changes = self.state.subscribe();
        let _ = changes.wait_for(|count| count.draining).await;
    }

    #[cfg_attr(windows, allow(dead_code))]
    /// Starts to drain. False when a handover drains already.
    pub fn begin(&self) -> bool {
        self.state
            .send_if_modified(|count| !std::mem::replace(&mut count.draining, true))
    }

    #[cfg_attr(windows, allow(dead_code))]
    pub fn end(&self) {
        self.state.send_modify(|count| count.draining = false);
    }

    #[cfg_attr(windows, allow(dead_code))]
    /// Waits until no work is counted; the count that is left after `timeout`.
    pub async fn idle(&self, timeout: Duration) -> Result<(), usize> {
        let mut changes = self.state.subscribe();
        match tokio::time::timeout(timeout, changes.wait_for(|count| count.work == 0)).await {
            Ok(_) => Ok(()),
            Err(_) => Err(self.state.borrow().work),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn draining_waits_for_held_work_and_holds_back_new_work() {
        let busy = Busy::new();
        let held = busy.hold();
        assert!(busy.begin());
        assert!(!busy.begin());
        assert_eq!(busy.idle(Duration::from_millis(20)).await, Err(1));
        let waiting = tokio::spawn({
            let busy = busy.clone();
            async move { drop(busy.work().await) }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waiting.is_finished());
        drop(held);
        assert_eq!(busy.idle(Duration::from_secs(1)).await, Ok(()));
        busy.end();
        waiting.await.unwrap();
    }
}
