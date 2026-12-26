use std::time::{Duration, Instant};

/// Time for deadlines and pauses; tests replace it so that pauses pass at once.
#[derive(Clone, Default)]
pub(crate) enum Clock {
    #[default]
    Real,
    #[cfg(test)]
    Fake(std::sync::Arc<fake::FakeClock>),
}

impl Clock {
    pub(crate) fn now(&self) -> Instant {
        match self {
            Self::Real => Instant::now(),
            #[cfg(test)]
            Self::Fake(clock) => clock.now(),
        }
    }

    pub(crate) async fn sleep(&self, duration: Duration) {
        match self {
            Self::Real => tokio::time::sleep(duration).await,
            #[cfg(test)]
            Self::Fake(clock) => clock.sleep(duration).await,
        }
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// A clock that moves only when the code sleeps or a test advances it.
    pub(crate) struct FakeClock {
        start: Instant,
        state: Mutex<State>,
    }

    #[derive(Default)]
    struct State {
        elapsed: Duration,
        sleeps: Vec<Duration>,
    }

    impl FakeClock {
        pub(crate) fn new() -> Self {
            Self {
                start: Instant::now(),
                state: Mutex::default(),
            }
        }

        pub(crate) fn now(&self) -> Instant {
            self.start + self.elapsed()
        }

        pub(crate) fn elapsed(&self) -> Duration {
            self.state.lock().unwrap().elapsed
        }

        pub(crate) fn advance(&self, duration: Duration) {
            self.state.lock().unwrap().elapsed += duration;
        }

        /// The pauses of the code under test, in seconds.
        pub(crate) fn sleeps(&self) -> Vec<f64> {
            let state = self.state.lock().unwrap();
            state.sleeps.iter().map(Duration::as_secs_f64).collect()
        }

        pub(crate) async fn sleep(&self, duration: Duration) {
            {
                let mut state = self.state.lock().unwrap();
                state.sleeps.push(duration);
                state.elapsed += duration;
            }
            tokio::task::yield_now().await;
        }
    }
}
