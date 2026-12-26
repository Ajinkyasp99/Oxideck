//! One-time pairing codes.

use crate::identity::random_id;
use aws_lc_rs::digest::{SHA256, digest};
use std::time::{Duration, Instant};

pub const CODE_LIFETIME: Duration = Duration::from_secs(120);

/// Holds at most one valid code. Asking for a new one cancels the old one.
#[derive(Default)]
pub struct Pairing {
    current: Option<(String, Instant)>,
}

impl Pairing {
    pub fn new_code(&mut self, now: Instant) -> String {
        let code = random_id();
        self.current = Some((code.clone(), now + CODE_LIFETIME));
        code
    }

    pub fn cancel(&mut self) {
        self.current = None;
    }

    pub fn is_waiting(&self, now: Instant) -> bool {
        self.current
            .as_ref()
            .is_some_and(|(_, expires)| now < *expires)
    }

    /// Uses up the code. False if it is wrong, already used or too old.
    pub fn redeem(&mut self, code: &str, now: Instant) -> bool {
        // Comparing digests keeps the time taken from revealing the code.
        let valid = self.is_waiting(now)
            && self.current.as_ref().is_some_and(|(current, _)| {
                digest(&SHA256, current.as_bytes()).as_ref()
                    == digest(&SHA256, code.as_bytes()).as_ref()
            });
        if valid {
            self.current = None;
        }
        valid
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_works_once() {
        let (mut pairing, now) = (Pairing::default(), Instant::now());
        let code = pairing.new_code(now);

        assert!(pairing.redeem(&code, now));
        assert!(!pairing.redeem(&code, now));
    }

    #[test]
    fn a_wrong_code_fails_and_leaves_the_right_one_usable() {
        let (mut pairing, now) = (Pairing::default(), Instant::now());
        let code = pairing.new_code(now);

        assert!(!pairing.redeem("wrong", now));
        assert!(pairing.redeem(&code, now));
    }

    #[test]
    fn a_code_expires() {
        let (mut pairing, now) = (Pairing::default(), Instant::now());
        let code = pairing.new_code(now);

        assert!(pairing.is_waiting(now + CODE_LIFETIME - Duration::from_secs(1)));
        assert!(!pairing.redeem(&code, now + CODE_LIFETIME));
    }

    #[test]
    fn a_new_code_cancels_the_old_one() {
        let (mut pairing, now) = (Pairing::default(), Instant::now());
        let old = pairing.new_code(now);
        let new = pairing.new_code(now);

        assert!(!pairing.redeem(&old, now));
        assert!(pairing.redeem(&new, now));
    }
}
