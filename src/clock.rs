//! The clock for code that waits. Tests get a simulated one with the same interface, in which time
//! passes only during `sleep`, and `sleep` returns at once. Each test thread has its own.

#[cfg(not(test))]
pub use std::{thread::sleep, time::Instant};

#[cfg(test)]
pub use simulated::{Instant, sleep};

#[cfg(test)]
mod simulated {
    use std::cell::Cell;
    use std::ops::{Add, Sub};
    use std::time::Duration;

    thread_local! {
        static NOW: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub struct Instant(Duration);

    impl Instant {
        pub fn now() -> Self {
            Self(NOW.get())
        }

        pub fn elapsed(self) -> Duration {
            Self::now() - self
        }
    }

    impl Add<Duration> for Instant {
        type Output = Self;

        fn add(self, duration: Duration) -> Self {
            Self(self.0 + duration)
        }
    }

    impl Sub for Instant {
        type Output = Duration;

        fn sub(self, earlier: Self) -> Duration {
            self.0.saturating_sub(earlier.0)
        }
    }

    pub fn sleep(duration: Duration) {
        NOW.set(NOW.get() + duration);
    }
}
