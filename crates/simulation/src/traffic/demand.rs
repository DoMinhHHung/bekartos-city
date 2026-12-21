//! Deterministic time-of-day departure cadence and weighted activity selection.

const SECONDS_PER_DAY: f64 = 86_400.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DemandPeriod {
    Overnight,
    MorningPeak,
    Midday,
    EveningPeak,
    LateEvening,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommuteDirection {
    HomeToWork,
    WorkToHome,
    Balanced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DemandCadence {
    pub period: DemandPeriod,
    pub commute_direction: CommuteDirection,
    pub gateway_interval_seconds: u64,
    pub activity_interval_seconds: u64,
}

/// Maps elapsed game time onto a repeating 24-hour demand profile.
/// Non-finite clocks safely fall back to midnight rather than producing an unbounded cadence.
pub fn demand_cadence_at(game_seconds: f64) -> DemandCadence {
    let seconds = if game_seconds.is_finite() {
        game_seconds.rem_euclid(SECONDS_PER_DAY).floor() as u32
    } else {
        0
    };
    let hour = seconds / 3_600;

    match hour {
        6..=9 => DemandCadence {
            period: DemandPeriod::MorningPeak,
            commute_direction: CommuteDirection::HomeToWork,
            gateway_interval_seconds: 1,
            activity_interval_seconds: 3,
        },
        10..=15 => DemandCadence {
            period: DemandPeriod::Midday,
            commute_direction: CommuteDirection::Balanced,
            gateway_interval_seconds: 2,
            activity_interval_seconds: 5,
        },
        16..=19 => DemandCadence {
            period: DemandPeriod::EveningPeak,
            commute_direction: CommuteDirection::WorkToHome,
            gateway_interval_seconds: 1,
            activity_interval_seconds: 3,
        },
        20..=21 => DemandCadence {
            period: DemandPeriod::LateEvening,
            commute_direction: CommuteDirection::Balanced,
            gateway_interval_seconds: 3,
            activity_interval_seconds: 8,
        },
        _ => DemandCadence {
            period: DemandPeriod::Overnight,
            commute_direction: CommuteDirection::Balanced,
            gateway_interval_seconds: 6,
            activity_interval_seconds: 12,
        },
    }
}

/// Selects an index by positive integer weight using a deterministic ticket.
/// Zero-weight entries are ignored; an empty or all-zero set has no selection.
pub fn weighted_index(weights: &[u16], ticket: u64) -> Option<usize> {
    let total = weights
        .iter()
        .try_fold(0_u64, |sum, weight| sum.checked_add(u64::from(*weight)))?;
    if total == 0 {
        return None;
    }

    let mut remaining = ticket % total;
    for (index, weight) in weights.iter().copied().enumerate() {
        let weight = u64::from(weight);
        if remaining < weight {
            return Some(index);
        }
        remaining -= weight;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demand_cadence_changes_at_day_period_boundaries_and_wraps() {
        let overnight = demand_cadence_at(0.0);
        assert_eq!(overnight.period, DemandPeriod::Overnight);
        assert!(overnight.gateway_interval_seconds > 1);
        assert!(overnight.activity_interval_seconds > 3);
        let morning_peak = demand_cadence_at(6.0 * 3_600.0);
        assert_eq!(morning_peak.gateway_interval_seconds, 1);
        assert_eq!(morning_peak.activity_interval_seconds, 3);
        assert_eq!(morning_peak.commute_direction, CommuteDirection::HomeToWork);
        assert_eq!(
            demand_cadence_at(6.0 * 3_600.0).period,
            DemandPeriod::MorningPeak
        );
        assert_eq!(
            demand_cadence_at(10.0 * 3_600.0).period,
            DemandPeriod::Midday
        );
        let evening_peak = demand_cadence_at(16.0 * 3_600.0);
        assert_eq!(evening_peak.period, DemandPeriod::EveningPeak);
        assert_eq!(evening_peak.commute_direction, CommuteDirection::WorkToHome);
        assert_eq!(
            demand_cadence_at(10.0 * 3_600.0).commute_direction,
            CommuteDirection::Balanced
        );
        assert_eq!(
            demand_cadence_at(20.0 * 3_600.0).period,
            DemandPeriod::LateEvening
        );
        assert_eq!(
            demand_cadence_at(22.0 * 3_600.0).period,
            DemandPeriod::Overnight
        );
        assert_eq!(
            demand_cadence_at(SECONDS_PER_DAY).period,
            DemandPeriod::Overnight
        );
    }

    #[test]
    fn invalid_clock_values_fall_back_to_a_bounded_overnight_profile() {
        assert_eq!(
            demand_cadence_at(f64::NAN),
            demand_cadence_at(f64::INFINITY)
        );
        assert_eq!(
            demand_cadence_at(f64::NEG_INFINITY).gateway_interval_seconds,
            6
        );
    }

    #[test]
    fn weighted_selection_is_deterministic_and_respects_population_weights() {
        let selected: Vec<_> = (0..8)
            .map(|ticket| weighted_index(&[1, 3], ticket).unwrap())
            .collect();
        assert_eq!(selected, vec![0, 1, 1, 1, 0, 1, 1, 1]);
    }

    #[test]
    fn zero_weights_are_ignored_and_empty_inputs_are_rejected() {
        assert_eq!(weighted_index(&[0, 2, 0], 0), Some(1));
        assert_eq!(weighted_index(&[0, 0], 99), None);
        assert_eq!(weighted_index(&[], 99), None);
    }
}
