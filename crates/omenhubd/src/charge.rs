//! Decides when the battery may charge.

/// How far below the limit charging starts again, so a full laptop on its charger does not
/// switch back and forth.
const RESUME_BELOW: u8 = 5;

/// Whether charging should be held, or `None` to leave the switch as it is.
///
/// The switch is a firmware setting that outlives the service and a reboot, so without a limit
/// it must be found and undone wherever it was left.
pub fn hold(percent: u8, limit: Option<u8>, held: bool) -> Option<bool> {
    let want = match limit {
        None => false,
        Some(limit) if percent >= limit => true,
        Some(limit) if percent <= limit.saturating_sub(RESUME_BELOW) => false,
        // In between: a battery on its way up goes on, one on its way down rests.
        Some(_) => held,
    };
    (want != held).then_some(want)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charging_stops_at_the_limit_and_resumes_below_it() {
        let mut held = false;
        let mut switched = Vec::new();
        let up_and_down = (70..=80).chain((70..80).rev()).chain(70..=80);
        for percent in up_and_down {
            if let Some(now) = hold(percent, Some(80), held) {
                held = now;
                switched.push((percent, now));
            }
        }
        assert_eq!(switched, [(80, true), (75, false), (80, true)]);
    }

    #[test]
    fn a_lower_limit_takes_effect_at_once() {
        assert_eq!(hold(90, Some(60), false), Some(true));
    }

    #[test]
    fn a_higher_limit_lets_it_charge_again() {
        assert_eq!(hold(60, Some(80), true), Some(false));
    }

    #[test]
    fn without_a_limit_the_switch_is_undone() {
        assert_eq!(hold(100, None, true), Some(false));
        assert_eq!(hold(10, None, true), Some(false), "also when it runs on the battery");
        assert_eq!(hold(50, None, false), None);
    }

    #[test]
    fn between_the_two_nothing_changes() {
        assert_eq!(hold(77, Some(80), true), None);
        assert_eq!(hold(77, Some(80), false), None);
    }
}
