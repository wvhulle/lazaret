use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdleCheck {
    StayRunning,
    ExitWhileIdle,
}

#[derive(Debug, Default)]
pub struct AdminServiceActivity {
    running_request_count: AtomicUsize,
    request_finished_recently: AtomicBool,
}

impl AdminServiceActivity {
    pub fn start_request(self: &Arc<Self>) -> RunningRequestGuard {
        self.running_request_count.fetch_add(1, Ordering::SeqCst);
        RunningRequestGuard {
            admin_service_activity: Arc::clone(self),
        }
    }

    pub fn idle_check(&self) -> IdleCheck {
        let finished_recently = self.request_finished_recently.swap(false, Ordering::SeqCst);
        let requests_running = self.running_request_count.load(Ordering::SeqCst) > 0;
        if finished_recently || requests_running {
            IdleCheck::StayRunning
        } else {
            IdleCheck::ExitWhileIdle
        }
    }
}

#[derive(Debug)]
pub struct RunningRequestGuard {
    admin_service_activity: Arc<AdminServiceActivity>,
}

impl Drop for RunningRequestGuard {
    fn drop(&mut self) {
        self.admin_service_activity
            .request_finished_recently
            .store(true, Ordering::SeqCst);
        self.admin_service_activity
            .running_request_count
            .fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod request_activity_tests {
    use super::*;

    #[test]
    fn the_service_stays_while_any_overlapping_request_runs() {
        let admin_service_activity = Arc::new(AdminServiceActivity::default());
        let first_request = admin_service_activity.start_request();
        let second_request = admin_service_activity.start_request();
        drop(first_request);
        assert_eq!(admin_service_activity.idle_check(), IdleCheck::StayRunning);
        assert_eq!(admin_service_activity.idle_check(), IdleCheck::StayRunning);
        drop(second_request);
        assert_eq!(admin_service_activity.idle_check(), IdleCheck::StayRunning);
        assert_eq!(
            admin_service_activity.idle_check(),
            IdleCheck::ExitWhileIdle
        );
    }

    #[test]
    fn an_idle_service_without_requests_exits() {
        let admin_service_activity = Arc::new(AdminServiceActivity::default());
        assert_eq!(
            admin_service_activity.idle_check(),
            IdleCheck::ExitWhileIdle
        );
    }
}
