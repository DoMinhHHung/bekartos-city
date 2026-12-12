use std::{
    collections::BTreeMap,
    num::{NonZeroU8, NonZeroU32},
};

use bevy_ecs::prelude::Resource;
use serde::{Deserialize, Serialize};

use crate::{BuildingKind, LotId, ZoneKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u64")]
pub struct BuildingId(u64);

impl BuildingId {
    pub const fn new(value: u64) -> Option<Self> {
        if value == 0 { None } else { Some(Self(value)) }
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

impl TryFrom<u64> for BuildingId {
    type Error = &'static str;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        Self::new(value).ok_or("building ID zero is reserved")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildingIdError {
    Exhausted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "BuildingIdAllocatorRepr")]
pub struct BuildingIdAllocator {
    next: u64,
}

#[derive(Deserialize)]
struct BuildingIdAllocatorRepr {
    next: u64,
}

impl TryFrom<BuildingIdAllocatorRepr> for BuildingIdAllocator {
    type Error = &'static str;

    fn try_from(value: BuildingIdAllocatorRepr) -> Result<Self, Self::Error> {
        Self::from_next_id(value.next).ok_or("building allocator next ID zero is reserved")
    }
}

impl Default for BuildingIdAllocator {
    fn default() -> Self {
        Self { next: 1 }
    }
}

impl BuildingIdAllocator {
    pub const fn from_next_id(next: u64) -> Option<Self> {
        if next == 0 { None } else { Some(Self { next }) }
    }

    pub const fn next_id(&self) -> u64 {
        self.next
    }

    pub const fn has_issued(&self, id: BuildingId) -> bool {
        id.0 > 0 && id.0 < self.next
    }

    pub fn allocate(&mut self) -> Result<BuildingId, BuildingIdError> {
        let following = self.next.checked_add(1).ok_or(BuildingIdError::Exhausted)?;
        let id = BuildingId(self.next);
        self.next = following;
        Ok(id)
    }
}

impl BuildingKind {
    pub const fn required_zone(self) -> Option<ZoneKind> {
        match self {
            Self::Residential => Some(ZoneKind::Residential),
            Self::Commercial => Some(ZoneKind::Commercial),
            Self::Industrial => Some(ZoneKind::Industrial),
            Self::Civic => None,
        }
    }
}

impl ZoneKind {
    pub const fn building_kind(self) -> Option<BuildingKind> {
        match self {
            Self::None => None,
            Self::Residential => Some(BuildingKind::Residential),
            Self::Commercial => Some(BuildingKind::Commercial),
            Self::Industrial => Some(BuildingKind::Industrial),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BuildingLevel(NonZeroU8);

impl BuildingLevel {
    pub const MIN: Self = Self(NonZeroU8::MIN);

    pub const fn new(level: u8) -> Option<Self> {
        match NonZeroU8::new(level) {
            Some(level) => Some(Self(level)),
            None => None,
        }
    }

    pub const fn get(self) -> u8 {
        self.0.get()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConstructionState {
    Underway { progress: u32, required: NonZeroU32 },
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingState {
    pub kind: BuildingKind,
    pub level: BuildingLevel,
    pub capacity: u32,
    pub residents: u32,
    pub jobs: u32,
    pub construction: ConstructionState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildingStateError {
    UnsupportedKind(BuildingKind),
    ResidentsOnNonResidential,
    JobsOnNonWorkplace,
    ResidentsExceedCapacity,
    JobsExceedCapacity,
    ConstructionProgressOutOfRange,
    OccupiedWhileUnderConstruction,
}

impl BuildingState {
    pub fn validate(&self) -> Result<(), BuildingStateError> {
        match self.kind {
            BuildingKind::Residential => {
                if self.jobs != 0 {
                    return Err(BuildingStateError::JobsOnNonWorkplace);
                }
            }
            BuildingKind::Commercial | BuildingKind::Industrial => {
                if self.residents != 0 {
                    return Err(BuildingStateError::ResidentsOnNonResidential);
                }
            }
            BuildingKind::Civic => return Err(BuildingStateError::UnsupportedKind(self.kind)),
        }
        if self.residents > self.capacity {
            return Err(BuildingStateError::ResidentsExceedCapacity);
        }
        if self.jobs > self.capacity {
            return Err(BuildingStateError::JobsExceedCapacity);
        }
        if let ConstructionState::Underway { progress, required } = self.construction {
            if progress >= required.get() {
                return Err(BuildingStateError::ConstructionProgressOutOfRange);
            }
            if self.residents != 0 || self.jobs != 0 {
                return Err(BuildingStateError::OccupiedWhileUnderConstruction);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingRecord {
    pub id: BuildingId,
    pub lot: LotId,
    pub state: BuildingState,
    pub removal_policy: RemovalPolicy,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildingSnapshot {
    pub records: BTreeMap<BuildingId, BuildingRecord>,
    pub revision: u64,
    pub generation: u64,
}

impl BuildingSnapshot {
    pub fn replace(&mut self, records: impl IntoIterator<Item = BuildingRecord>) {
        self.records = records
            .into_iter()
            .map(|record| (record.id, record))
            .collect();
        self.revision = self.revision.saturating_add(1);
        self.generation = self.generation.saturating_add(1);
    }

    pub fn apply_change(&mut self, change: BuildingChanged) {
        let changed = match change.kind {
            BuildingChangeKind::Created | BuildingChangeKind::Updated => {
                let record = BuildingRecord {
                    id: change.id,
                    lot: change.lot,
                    state: change.state,
                    removal_policy: change.removal_policy,
                };
                self.records.insert(change.id, record) != Some(record)
            }
            BuildingChangeKind::Removed => self.records.remove(&change.id).is_some(),
        };
        if changed {
            self.revision = self.revision.saturating_add(1);
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &BuildingRecord> {
        self.records.values()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemovalPolicy {
    Immediate,
    #[default]
    RequireConfirmation,
}

impl BuildingState {
    pub const fn default_capacity_for_density(density: crate::ZoneDensity) -> u32 {
        match density {
            crate::ZoneDensity::Low => 8,
            crate::ZoneDensity::High => 24,
        }
    }

    pub fn for_zone(zone: ZoneKind, density: crate::ZoneDensity) -> Option<Self> {
        let kind = zone.building_kind()?;
        let capacity = Self::default_capacity_for_density(density);
        Some(Self {
            kind,
            level: BuildingLevel::MIN,
            capacity,
            residents: 0,
            jobs: 0,
            construction: ConstructionState::Complete,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateBuildingRequested {
    pub lot: LotId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemolishBuildingRequested {
    pub id: BuildingId,
    pub approval: DemolitionApproval,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DemolitionApproval {
    #[default]
    NotRequired,
    Confirmed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildingChangeKind {
    Created,
    Updated,
    Removed,
}

#[derive(bevy_ecs::prelude::Message, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingChanged {
    pub id: BuildingId,
    pub lot: LotId,
    pub state: BuildingState,
    pub removal_policy: RemovalPolicy,
    pub kind: BuildingChangeKind,
}

#[cfg(test)]
mod removal_policy_tests {
    use super::*;
    use crate::{TileCoord, ZoneDensity};

    #[test]
    fn low_and_high_density_buildings_use_documented_capacities() {
        let low = BuildingState::for_zone(ZoneKind::Residential, ZoneDensity::Low).unwrap();
        let high = BuildingState::for_zone(ZoneKind::Residential, ZoneDensity::High).unwrap();
        assert_eq!(low.capacity, 8);
        assert_eq!(high.capacity, 24);
    }

    #[test]
    fn confirmation_is_the_safe_default_and_immediate_is_explicit_metadata() {
        assert_eq!(RemovalPolicy::default(), RemovalPolicy::RequireConfirmation);
        let immediate = BuildingRecord {
            id: BuildingId::new(1).expect("non-zero building ID"),
            lot: LotId::from_tile(TileCoord { x: 1, y: 1 }),
            state: BuildingState::for_zone(ZoneKind::Residential, ZoneDensity::Low).unwrap(),
            removal_policy: RemovalPolicy::Immediate,
        };
        assert_eq!(immediate.removal_policy, RemovalPolicy::Immediate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn residential() -> BuildingState {
        BuildingState {
            kind: BuildingKind::Residential,
            level: BuildingLevel::MIN,
            capacity: 10,
            residents: 4,
            jobs: 0,
            construction: ConstructionState::Complete,
        }
    }

    fn workplace(kind: BuildingKind) -> BuildingState {
        BuildingState {
            kind,
            capacity: 8,
            residents: 0,
            jobs: 5,
            ..residential()
        }
    }

    #[test]
    fn allocator_issues_unique_increasing_ids_in_a_stable_order() {
        let mut allocator = BuildingIdAllocator::default();
        let ids: Vec<_> = (0..5)
            .map(|_| allocator.allocate().expect("allocation"))
            .collect();
        assert_eq!(
            ids.iter().map(|id| id.get()).collect::<Vec<_>>(),
            vec![1, 2, 3, 4, 5]
        );
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));

        let mut replay = BuildingIdAllocator::default();
        let again: Vec<_> = (0..5)
            .map(|_| replay.allocate().expect("allocation"))
            .collect();
        assert_eq!(ids, again);
    }

    #[test]
    fn allocator_overflow_is_an_error_and_does_not_mutate_or_wrap() {
        let mut allocator = BuildingIdAllocator::from_next_id(u64::MAX - 1).expect("valid");
        assert_eq!(allocator.allocate().expect("last id").get(), u64::MAX - 1);
        let exhausted = allocator;
        assert_eq!(allocator.allocate(), Err(BuildingIdError::Exhausted));
        assert_eq!(allocator, exhausted);
        assert_eq!(allocator.allocate(), Err(BuildingIdError::Exhausted));

        let mut at_max = BuildingIdAllocator::from_next_id(u64::MAX).expect("valid");
        assert_eq!(at_max.allocate(), Err(BuildingIdError::Exhausted));
        assert_eq!(at_max.next_id(), u64::MAX);
    }

    #[test]
    fn allocator_state_can_be_cloned_and_is_serializable() {
        fn assert_serde<T: Serialize + for<'de> Deserialize<'de>>() {}
        assert_serde::<BuildingIdAllocator>();
        assert_serde::<BuildingRecord>();
        assert_serde::<BuildingId>();

        let mut allocator = BuildingIdAllocator::default();
        allocator.allocate().expect("allocation");
        let restored = BuildingIdAllocator::from_next_id(allocator.next_id()).expect("valid");
        let snapshot = allocator;
        assert_eq!(snapshot, restored);

        let mut original = allocator;
        let mut copy = restored;
        assert_eq!(original.allocate(), copy.allocate());
    }

    #[test]
    fn allocator_knows_which_ids_it_has_issued() {
        let mut allocator = BuildingIdAllocator::default();
        let first = allocator.allocate().expect("allocation");
        assert!(allocator.has_issued(first));
        assert!(!allocator.has_issued(BuildingId(allocator.next_id())));
    }

    #[test]
    fn allocator_rejects_zero_as_next_id_and_never_reports_id_zero_as_issued() {
        assert_eq!(BuildingIdAllocator::from_next_id(0), None);

        let allocator = BuildingIdAllocator::default();
        assert!(!allocator.has_issued(BuildingId(0)));

        let mut allocator = allocator;
        allocator.allocate().expect("allocation");
        assert!(!allocator.has_issued(BuildingId(0)));
    }

    #[test]
    fn serde_input_rejects_reserved_zero_ids() {
        assert!(BuildingId::try_from(0).is_err());
        assert!(BuildingId::try_from(1).is_ok());
        assert!(BuildingIdAllocator::try_from(BuildingIdAllocatorRepr { next: 0 }).is_err());
    }

    #[test]
    fn building_snapshot_applies_changes_incrementally_without_replacing_generation() {
        use crate::TileCoord;

        let id = BuildingId::new(1).expect("non-zero ID");
        let lot = LotId::from_tile(TileCoord { x: 3, y: 4 });
        let state = residential();
        let mut snapshot = BuildingSnapshot::default();
        let created = BuildingChanged {
            id,
            lot,
            state,
            removal_policy: RemovalPolicy::RequireConfirmation,
            kind: BuildingChangeKind::Created,
        };

        snapshot.apply_change(created);
        assert_eq!(snapshot.revision, 1);
        assert_eq!(snapshot.generation, 0);
        assert_eq!(
            snapshot.records.get(&id),
            Some(&BuildingRecord {
                id,
                lot,
                state,
                removal_policy: RemovalPolicy::RequireConfirmation,
            })
        );

        let updated_state = BuildingState {
            capacity: 12,
            ..state
        };
        snapshot.apply_change(BuildingChanged {
            state: updated_state,
            kind: BuildingChangeKind::Updated,
            ..created
        });
        assert_eq!(snapshot.revision, 2);
        assert_eq!(snapshot.generation, 0);
        assert_eq!(snapshot.records.get(&id).unwrap().state, updated_state);

        snapshot.apply_change(BuildingChanged {
            kind: BuildingChangeKind::Removed,
            ..created
        });
        assert!(snapshot.records.is_empty());
        assert_eq!(snapshot.revision, 3);
        assert_eq!(snapshot.generation, 0);

        snapshot.apply_change(BuildingChanged {
            kind: BuildingChangeKind::Removed,
            ..created
        });
        assert_eq!(snapshot.revision, 3, "removing a missing ID is a no-op");
    }

    #[test]
    fn building_snapshot_replace_advances_generation_and_rebuilds_id_index() {
        use crate::TileCoord;

        let id = BuildingId::new(2).expect("non-zero ID");
        let record = BuildingRecord {
            id,
            lot: LotId::from_tile(TileCoord { x: 1, y: -2 }),
            state: residential(),
            removal_policy: RemovalPolicy::Immediate,
        };
        let mut snapshot = BuildingSnapshot::default();
        snapshot.replace([record]);

        assert_eq!(snapshot.revision, 1);
        assert_eq!(snapshot.generation, 1);
        assert_eq!(snapshot.records.get(&id), Some(&record));
        assert_eq!(snapshot.iter().copied().collect::<Vec<_>>(), vec![record]);
    }

    #[test]
    fn zone_and_building_kind_mapping_is_consistent() {
        for zone in [
            ZoneKind::Residential,
            ZoneKind::Commercial,
            ZoneKind::Industrial,
        ] {
            let kind = zone.building_kind().expect("R/C/I zone has a kind");
            assert_eq!(kind.required_zone(), Some(zone));
        }
        assert_eq!(ZoneKind::None.building_kind(), None);
        assert_eq!(BuildingKind::Civic.required_zone(), None);
    }

    #[test]
    fn level_zero_is_unrepresentable() {
        assert_eq!(BuildingLevel::new(0), None);
        assert_eq!(BuildingLevel::new(3).map(BuildingLevel::get), Some(3));
        assert_eq!(BuildingLevel::MIN.get(), 1);
    }

    #[test]
    fn valid_states_pass_validation() {
        assert_eq!(residential().validate(), Ok(()));
        assert_eq!(workplace(BuildingKind::Commercial).validate(), Ok(()));
        assert_eq!(workplace(BuildingKind::Industrial).validate(), Ok(()));
        let full = BuildingState {
            residents: 10,
            ..residential()
        };
        assert_eq!(full.validate(), Ok(()));
    }

    #[test]
    fn residents_cannot_exceed_capacity() {
        let state = BuildingState {
            residents: 11,
            ..residential()
        };
        assert_eq!(
            state.validate(),
            Err(BuildingStateError::ResidentsExceedCapacity)
        );
    }

    #[test]
    fn jobs_cannot_exceed_capacity() {
        for kind in [BuildingKind::Commercial, BuildingKind::Industrial] {
            let state = BuildingState {
                jobs: 9,
                ..workplace(kind)
            };
            assert_eq!(
                state.validate(),
                Err(BuildingStateError::JobsExceedCapacity)
            );
        }
    }

    #[test]
    fn residential_buildings_carry_residents_not_jobs() {
        let state = BuildingState {
            jobs: 1,
            ..residential()
        };
        assert_eq!(
            state.validate(),
            Err(BuildingStateError::JobsOnNonWorkplace)
        );
    }

    #[test]
    fn workplaces_carry_jobs_not_residents() {
        for kind in [BuildingKind::Commercial, BuildingKind::Industrial] {
            let state = BuildingState {
                residents: 1,
                ..workplace(kind)
            };
            assert_eq!(
                state.validate(),
                Err(BuildingStateError::ResidentsOnNonResidential)
            );
        }
    }

    #[test]
    fn civic_buildings_are_reserved_and_rejected() {
        let state = BuildingState {
            kind: BuildingKind::Civic,
            residents: 0,
            jobs: 0,
            ..residential()
        };
        assert_eq!(
            state.validate(),
            Err(BuildingStateError::UnsupportedKind(BuildingKind::Civic))
        );
    }

    #[test]
    fn construction_progress_must_stay_below_its_required_bound() {
        let required = NonZeroU32::new(100).expect("non-zero");
        let underway = |progress| BuildingState {
            residents: 0,
            construction: ConstructionState::Underway { progress, required },
            ..residential()
        };
        assert_eq!(underway(0).validate(), Ok(()));
        assert_eq!(underway(99).validate(), Ok(()));
        assert_eq!(
            underway(100).validate(),
            Err(BuildingStateError::ConstructionProgressOutOfRange)
        );
        assert_eq!(
            underway(u32::MAX).validate(),
            Err(BuildingStateError::ConstructionProgressOutOfRange)
        );
    }

    #[test]
    fn buildings_under_construction_cannot_be_occupied() {
        let required = NonZeroU32::new(10).expect("non-zero");
        let state = BuildingState {
            construction: ConstructionState::Underway {
                progress: 1,
                required,
            },
            ..residential()
        };
        assert_eq!(
            state.validate(),
            Err(BuildingStateError::OccupiedWhileUnderConstruction)
        );
    }
}
