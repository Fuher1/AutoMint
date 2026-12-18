// SPDX-License-Identifier: Apache-2.0

//! Pure accrual arithmetic (#1583).
//!
//! Accrual pays `rate` points per hour. These helpers hold the "rate times
//! elapsed" calculation and the points-to-AMT split as plain functions over
//! integers, so they can be unit tested without a Soroban `Env` or a deployed
//! contract. The accrual contract is the only production caller; it maps a
//! `None` (overflow) to its own `ArithmeticOverflow` error.

/// Seconds in one accrual hour: `rate` is expressed in points per hour.
pub const SECONDS_PER_HOUR: u64 = 3600;

/// Seconds that count towards accrual between `last_claim_ts` and `now`,
/// capped at `max_window` so a dormant account cannot bank an unbounded
/// backlog. A clock that appears to run backwards yields 0.
pub fn capped_elapsed(now: u64, last_claim_ts: u64, max_window: u64) -> u64 {
    now.saturating_sub(last_claim_ts).min(max_window)
}

/// Whole points earned by accruing at `rate` points/hour for `elapsed`
/// seconds, on top of a sub-point `leftover` carried from the previous
/// settlement (in point-seconds, always `< SECONDS_PER_HOUR` when produced by
/// this function).
///
/// Returns `(points, new_leftover)` where `new_leftover` is the sub-point
/// remainder to carry into the next settlement, so splitting an interval into
/// several shorter ones never loses accrual. Returns `None` on overflow.
pub fn accrued_points(rate: u64, elapsed: u64, leftover: u64) -> Option<(u64, u64)> {
    let numerator = (elapsed as u128)
        .checked_mul(rate as u128)?
        .checked_add(leftover as u128)?;
    let hour = SECONDS_PER_HOUR as u128;
    let points = u64::try_from(numerator / hour).ok()?;
    Some((points, (numerator % hour) as u64))
}

/// Split `points` into whole AMT tokens at `points_per_amt` points each.
///
/// Returns `(whole_amt, remaining_points)`. Returns `None` when
/// `points_per_amt` is zero.
pub fn points_to_amt(points: u64, points_per_amt: u64) -> Option<(u64, u64)> {
    if points_per_amt == 0 {
        return None;
    }
    Some((points / points_per_amt, points % points_per_amt))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = SECONDS_PER_HOUR;

    #[test]
    fn capped_elapsed_is_the_plain_difference_under_the_cap() {
        assert_eq!(capped_elapsed(1_000, 400, 10_000), 600);
    }

    #[test]
    fn capped_elapsed_is_clamped_to_the_window() {
        assert_eq!(capped_elapsed(100 * HOUR, 0, 30 * HOUR), 30 * HOUR);
    }

    #[test]
    fn capped_elapsed_is_zero_when_the_clock_runs_backwards() {
        assert_eq!(capped_elapsed(10, 50, u64::MAX), 0);
    }

    #[test]
    fn zero_elapsed_or_zero_rate_earns_nothing() {
        assert_eq!(accrued_points(100, 0, 0), Some((0, 0)));
        assert_eq!(accrued_points(0, 10 * HOUR, 0), Some((0, 0)));
    }

    #[test]
    fn whole_hours_pay_rate_per_hour() {
        assert_eq!(accrued_points(1, HOUR, 0), Some((1, 0)));
        assert_eq!(accrued_points(25, 4 * HOUR, 0), Some((100, 0)));
        assert_eq!(accrued_points(500, 24 * HOUR, 0), Some((12_000, 0)));
    }

    #[test]
    fn partial_hours_carry_the_remainder() {
        // 1 point/hour for 90 minutes: 1 point, half an hour of point-seconds left.
        assert_eq!(accrued_points(1, 90 * 60, 0), Some((1, 1800)));
        // A sub-hour interval at rate 1 earns no whole point.
        assert_eq!(accrued_points(1, 59 * 60, 0), Some((0, 59 * 60)));
    }

    #[test]
    fn leftover_completes_a_point() {
        assert_eq!(accrued_points(1, 1800, 1800), Some((1, 0)));
        assert_eq!(accrued_points(1, 0, HOUR - 1), Some((0, HOUR - 1)));
    }

    #[test]
    fn splitting_an_interval_pays_the_same_as_one_long_interval() {
        let rate = 7;
        let (whole, _) = accrued_points(rate, 10 * HOUR + 123, 0).unwrap();
        let mut total = 0;
        let mut leftover = 0;
        for step in [1_000, 2_000, 3_000, 4_000, 10 * HOUR + 123 - 10_000] {
            let (p, l) = accrued_points(rate, step, leftover).unwrap();
            total += p;
            leftover = l;
        }
        assert_eq!(total, whole);
    }

    #[test]
    fn maximum_inputs_do_not_overflow_the_intermediate() {
        // u64::MAX * u64::MAX fits in u128, but the quotient overflows u64.
        assert_eq!(accrued_points(u64::MAX, u64::MAX, 0), None);
        // A large but representable result is returned exactly.
        assert_eq!(accrued_points(u64::MAX, HOUR, 0), Some((u64::MAX, 0)));
    }

    #[test]
    fn points_to_amt_splits_whole_tokens_and_remainder() {
        assert_eq!(points_to_amt(0, 100), Some((0, 0)));
        assert_eq!(points_to_amt(99, 100), Some((0, 99)));
        assert_eq!(points_to_amt(100, 100), Some((1, 0)));
        assert_eq!(points_to_amt(250, 100), Some((2, 50)));
    }

    #[test]
    fn points_to_amt_rejects_a_zero_divisor() {
        assert_eq!(points_to_amt(10, 0), None);
    }
}
