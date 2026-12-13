use std::collections::BTreeMap;

use bevy_ecs::prelude::Resource;
use game_shared::{
    BuildingId, BuildingIdAllocator, BuildingIdError, BuildingKind, BuildingRecord, BuildingState,
    BuildingStateError, LotError, LotId, MapResource, RemovalPolicy, RoadGraph, ZoneKind,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuildingRegistryError {
    Lot(LotError),
    InvalidState(BuildingStateError),
    ZoneMismatch {
        zone: ZoneKind,
        kind: BuildingKind,
    },
    LotOccupied(BuildingId),
    Id(BuildingIdError),
    #[cfg(test)]
    DuplicateLot(LotId),
    #[cfg(test)]
    DuplicateBuildingId(BuildingId),
    #[cfg(test)]
    IdNotIssued(BuildingId),
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BuildingRegistry {
    buildings: BTreeMap<LotId, BuildingRecord>,
    by_id: BTreeMap<BuildingId, LotId>,
    allocator: BuildingIdAllocator,
}

impl BuildingRegistry {
    #[cfg(test)]
    pub fn restore(
        allocator: BuildingIdAllocator,
        records: impl IntoIterator<Item = BuildingRecord>,
        map: &MapResource,
        roads: &RoadGraph,
    ) -> Result<Self, BuildingRegistryError> {
        let mut buildings = BTreeMap::new();
        let mut by_id = BTreeMap::new();
        for record in records {
            record
                .state
                .validate()
                .map_err(BuildingRegistryError::InvalidState)?;
            if !allocator.has_issued(record.id) {
                return Err(BuildingRegistryError::IdNotIssued(record.id));
            }
            let zone = record.lot.zone(map).map_err(BuildingRegistryError::Lot)?;
            if roads.has_road_tile(record.lot.tile()) {
                return Err(BuildingRegistryError::Lot(LotError::RoadOccupied));
            }
            if record.state.kind.required_zone() != Some(zone) {
                return Err(BuildingRegistryError::ZoneMismatch {
                    zone,
                    kind: record.state.kind,
                });
            }
            if by_id.contains_key(&record.id) {
                return Err(BuildingRegistryError::DuplicateBuildingId(record.id));
            }
            if buildings.contains_key(&record.lot) {
                return Err(BuildingRegistryError::DuplicateLot(record.lot));
            }
            by_id.insert(record.id, record.lot);
            buildings.insert(record.lot, record);
        }
        Ok(Self {
            buildings,
            by_id,
            allocator,
        })
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.buildings.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.buildings.is_empty()
    }

    pub fn get(&self, lot: LotId) -> Option<&BuildingRecord> {
        self.buildings.get(&lot)
    }

    pub fn find(&self, id: BuildingId) -> Option<&BuildingRecord> {
        let lot = self.by_id.get(&id)?;
        self.buildings.get(lot)
    }

    #[cfg(test)]
    pub fn iter(&self) -> impl Iterator<Item = &BuildingRecord> {
        self.buildings.values()
    }

    #[cfg(test)]
    pub fn allocator(&self) -> BuildingIdAllocator {
        self.allocator
    }

    #[cfg(test)]
    pub fn insert_new(
        &mut self,
        lot: LotId,
        state: BuildingState,
        map: &MapResource,
        roads: &RoadGraph,
    ) -> Result<BuildingId, BuildingRegistryError> {
        self.insert_new_with_policy(lot, state, RemovalPolicy::default(), map, roads)
    }

    #[cfg(test)]
    pub fn insert_new_with_policy(
        &mut self,
        lot: LotId,
        state: BuildingState,
        removal_policy: RemovalPolicy,
        map: &MapResource,
        roads: &RoadGraph,
    ) -> Result<BuildingId, BuildingRegistryError> {
        let zone = lot
            .developable_zone(map, roads)
            .map_err(BuildingRegistryError::Lot)?;
        self.insert_after_access_validation(lot, state, removal_policy, zone)
    }

    pub fn insert_new_with_geometry_policy(
        &mut self,
        lot: LotId,
        state: BuildingState,
        removal_policy: RemovalPolicy,
        map: &MapResource,
        roads: &RoadGraph,
        geometry: &game_shared::RoadGeometryNetwork,
    ) -> Result<BuildingId, BuildingRegistryError> {
        let zone = lot
            .developable_zone_with_geometry(map, roads, geometry)
            .map_err(BuildingRegistryError::Lot)?;
        self.insert_after_access_validation(lot, state, removal_policy, zone)
    }

    fn insert_after_access_validation(
        &mut self,
        lot: LotId,
        state: BuildingState,
        removal_policy: RemovalPolicy,
        zone: ZoneKind,
    ) -> Result<BuildingId, BuildingRegistryError> {
        state
            .validate()
            .map_err(BuildingRegistryError::InvalidState)?;
        if state.kind.required_zone() != Some(zone) {
            return Err(BuildingRegistryError::ZoneMismatch {
                zone,
                kind: state.kind,
            });
        }
        if let Some(existing) = self.buildings.get(&lot) {
            return Err(BuildingRegistryError::LotOccupied(existing.id));
        }
        let id = self
            .allocator
            .allocate()
            .map_err(BuildingRegistryError::Id)?;
        self.by_id.insert(id, lot);
        self.buildings.insert(
            lot,
            BuildingRecord {
                id,
                lot,
                state,
                removal_policy,
            },
        );
        Ok(id)
    }

    #[cfg(test)]
    pub fn remove(&mut self, lot: LotId) -> Option<BuildingRecord> {
        let record = self.buildings.remove(&lot)?;
        self.by_id.remove(&record.id);
        Some(record)
    }

    pub fn remove_by_id(&mut self, id: BuildingId) -> Option<BuildingRecord> {
        let lot = *self.by_id.get(&id)?;
        let record = *self.buildings.get(&lot)?;
        if record.id != id {
            return None;
        }
        self.buildings.remove(&lot);
        self.by_id.remove(&id);
        Some(record)
    }

    #[cfg(test)]
    pub fn has_consistent_indices(&self) -> bool {
        self.buildings.len() == self.by_id.len()
            && self
                .buildings
                .iter()
                .all(|(lot, rec)| rec.lot == *lot && self.by_id.get(&rec.id) == Some(lot))
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use game_shared::{BuildingLevel, ConstructionState, RoadType, TileCoord};

    use super::*;

    fn tile(x: i32, y: i32) -> TileCoord {
        TileCoord { x, y }
    }

    fn lot(x: i32, y: i32) -> LotId {
        LotId::from_tile(tile(x, y))
    }

    struct World {
        map: MapResource,
        roads: RoadGraph,
    }

    impl World {
        fn new() -> Self {
            let mut map = MapResource::new(10, 10, 16.0);
            let mut roads = RoadGraph::default();
            let plan = roads
                .plan_segment(&map, tile(1, 5), tile(8, 5), RoadType::Local)
                .expect("road should validate");
            roads
                .apply_segment(&mut map, plan)
                .expect("validated road plan should apply");
            Self { map, roads }
        }

        fn zone(&mut self, x: i32, y: i32, zone: ZoneKind) -> LotId {
            self.map.get_mut(tile(x, y)).expect("tile in bounds").zone = zone;
            lot(x, y)
        }
    }

    fn residential() -> BuildingState {
        BuildingState {
            kind: BuildingKind::Residential,
            level: BuildingLevel::MIN,
            capacity: 10,
            residents: 3,
            jobs: 0,
            construction: ConstructionState::Complete,
        }
    }

    fn commercial() -> BuildingState {
        BuildingState {
            kind: BuildingKind::Commercial,
            residents: 0,
            jobs: 4,
            ..residential()
        }
    }

    #[test]
    fn insert_issues_ids_in_call_order_and_iterates_in_lot_order() {
        let mut world = World::new();
        let late = world.zone(7, 4, ZoneKind::Residential);
        let early = world.zone(2, 4, ZoneKind::Residential);
        let middle = world.zone(4, 6, ZoneKind::Residential);
        let mut registry = BuildingRegistry::default();

        let id_late = registry
            .insert_new(late, residential(), &world.map, &world.roads)
            .expect("insert");
        let id_early = registry
            .insert_new(early, residential(), &world.map, &world.roads)
            .expect("insert");
        let id_middle = registry
            .insert_new(middle, residential(), &world.map, &world.roads)
            .expect("insert");

        assert_eq!([id_late.get(), id_early.get(), id_middle.get()], [1, 2, 3]);
        let order: Vec<_> = registry.iter().map(|record| record.lot).collect();
        let mut sorted = order.clone();
        sorted.sort();
        assert_eq!(order, sorted);
        assert_eq!(order, vec![early, middle, late]);
        assert_eq!(registry.len(), 3);
        assert_eq!(registry.find(id_early).map(|r| r.lot), Some(early));
        assert_eq!(registry.get(late).map(|r| r.id), Some(id_late));
    }

    #[test]
    fn at_most_one_building_per_lot() {
        let mut world = World::new();
        let target = world.zone(3, 4, ZoneKind::Residential);
        let mut registry = BuildingRegistry::default();
        let first = registry
            .insert_new(target, residential(), &world.map, &world.roads)
            .expect("insert");
        let before = registry.clone();

        assert_eq!(
            registry.insert_new(target, residential(), &world.map, &world.roads),
            Err(BuildingRegistryError::LotOccupied(first))
        );
        assert_eq!(registry, before);
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn invalid_lots_are_rejected_without_mutating_the_registry() {
        let mut world = World::new();
        let valid = world.zone(3, 4, ZoneKind::Residential);
        let no_frontage = world.zone(3, 8, ZoneKind::Residential);
        let mut registry = BuildingRegistry::default();
        registry
            .insert_new(valid, residential(), &world.map, &world.roads)
            .expect("insert");
        let before = registry.clone();

        let cases = [
            (lot(5, 4), LotError::NotZoned),
            (lot(5, 5), LotError::RoadOccupied),
            (lot(-1, 0), LotError::OutOfBounds),
            (lot(10, 10), LotError::OutOfBounds),
            (no_frontage, LotError::NoRoadFrontage),
        ];
        for (target, error) in cases {
            assert_eq!(
                registry.insert_new(target, residential(), &world.map, &world.roads),
                Err(BuildingRegistryError::Lot(error)),
                "lot {target:?}"
            );
            assert_eq!(registry, before, "lot {target:?}");
        }
    }

    #[test]
    fn create_and_restore_reject_road_graph_occupation_with_a_clear_tile_flag() {
        let mut map = MapResource::new(10, 10, 16.0);
        let mut roads = RoadGraph::default();
        let plan = roads
            .plan_segment(&map, tile(1, 5), tile(8, 5), RoadType::Local)
            .expect("road plan");
        roads
            .apply_segment(&mut map, plan)
            .expect("validated road plan should apply");

        let target = tile(3, 5);
        {
            let mut tile_data = map.get_mut(target).expect("road tile resident");
            tile_data.has_road = false;
            tile_data.zone = ZoneKind::Residential;
        }
        let target_lot = lot(target.x, target.y);

        let mut registry = BuildingRegistry::default();
        assert_eq!(
            registry.insert_new(target_lot, residential(), &map, &roads),
            Err(BuildingRegistryError::Lot(LotError::RoadOccupied))
        );

        let id = BuildingId::new(1).expect("non-zero ID");
        let record = BuildingRecord {
            id,
            lot: target_lot,
            state: residential(),
            removal_policy: RemovalPolicy::RequireConfirmation,
        };
        let allocator = BuildingIdAllocator::from_next_id(2).expect("issued ID");
        assert_eq!(
            BuildingRegistry::restore(allocator, [record], &map, &roads),
            Err(BuildingRegistryError::Lot(LotError::RoadOccupied))
        );
    }

    #[test]
    fn building_kind_must_match_the_lot_zone() {
        let mut world = World::new();
        let residential_lot = world.zone(3, 4, ZoneKind::Residential);
        let commercial_lot = world.zone(4, 4, ZoneKind::Commercial);
        let industrial_lot = world.zone(5, 4, ZoneKind::Industrial);
        let mut registry = BuildingRegistry::default();
        let before = registry.clone();

        let mismatches = [
            (residential_lot, commercial(), ZoneKind::Residential),
            (commercial_lot, residential(), ZoneKind::Commercial),
            (
                industrial_lot,
                BuildingState {
                    kind: BuildingKind::Commercial,
                    ..commercial()
                },
                ZoneKind::Industrial,
            ),
        ];
        for (target, state, zone) in mismatches {
            assert_eq!(
                registry.insert_new(target, state, &world.map, &world.roads),
                Err(BuildingRegistryError::ZoneMismatch {
                    zone,
                    kind: state.kind
                })
            );
            assert_eq!(registry, before);
        }

        registry
            .insert_new(residential_lot, residential(), &world.map, &world.roads)
            .expect("residential on residential");
        registry
            .insert_new(commercial_lot, commercial(), &world.map, &world.roads)
            .expect("commercial on commercial");
        registry
            .insert_new(
                industrial_lot,
                BuildingState {
                    kind: BuildingKind::Industrial,
                    ..commercial()
                },
                &world.map,
                &world.roads,
            )
            .expect("industrial on industrial");
    }

    #[test]
    fn civic_buildings_are_rejected_as_reserved() {
        let mut world = World::new();
        let target = world.zone(3, 4, ZoneKind::Residential);
        let mut registry = BuildingRegistry::default();
        let state = BuildingState {
            kind: BuildingKind::Civic,
            residents: 0,
            ..residential()
        };
        assert_eq!(
            registry.insert_new(target, state, &world.map, &world.roads),
            Err(BuildingRegistryError::InvalidState(
                BuildingStateError::UnsupportedKind(BuildingKind::Civic)
            ))
        );
        assert!(registry.is_empty());
        assert_eq!(registry.allocator(), BuildingIdAllocator::default());
    }

    #[test]
    fn invalid_states_are_rejected_without_partial_mutation() {
        let mut world = World::new();
        let residential_lot = world.zone(3, 4, ZoneKind::Residential);
        let commercial_lot = world.zone(4, 4, ZoneKind::Commercial);
        let mut registry = BuildingRegistry::default();
        let before = registry.clone();
        let required = NonZeroU32::new(10).expect("non-zero");

        let cases = [
            (
                residential_lot,
                BuildingState {
                    residents: 11,
                    ..residential()
                },
                BuildingStateError::ResidentsExceedCapacity,
            ),
            (
                residential_lot,
                BuildingState {
                    jobs: 1,
                    ..residential()
                },
                BuildingStateError::JobsOnNonWorkplace,
            ),
            (
                commercial_lot,
                BuildingState {
                    jobs: 5,
                    capacity: 4,
                    ..commercial()
                },
                BuildingStateError::JobsExceedCapacity,
            ),
            (
                commercial_lot,
                BuildingState {
                    residents: 1,
                    ..commercial()
                },
                BuildingStateError::ResidentsOnNonResidential,
            ),
            (
                residential_lot,
                BuildingState {
                    residents: 0,
                    construction: ConstructionState::Underway {
                        progress: 10,
                        required,
                    },
                    ..residential()
                },
                BuildingStateError::ConstructionProgressOutOfRange,
            ),
        ];
        for (target, state, error) in cases {
            assert_eq!(
                registry.insert_new(target, state, &world.map, &world.roads),
                Err(BuildingRegistryError::InvalidState(error))
            );
            assert_eq!(registry, before);
        }
    }

    #[test]
    fn removed_ids_are_never_reused() {
        let mut world = World::new();
        let target = world.zone(3, 4, ZoneKind::Residential);
        let other = world.zone(4, 4, ZoneKind::Residential);
        let mut registry = BuildingRegistry::default();
        let first = registry
            .insert_new(target, residential(), &world.map, &world.roads)
            .expect("insert");

        assert_eq!(registry.remove(target).map(|record| record.id), Some(first));
        assert!(registry.get(target).is_none());
        assert!(registry.find(first).is_none());

        let second = registry
            .insert_new(target, residential(), &world.map, &world.roads)
            .expect("reinsert on the same lot");
        let third = registry
            .insert_new(other, residential(), &world.map, &world.roads)
            .expect("insert");
        assert!(first < second && second < third);
        assert_eq!(registry.remove(lot(9, 9)), None);
    }

    #[test]
    fn exhausted_allocator_rejects_insert_without_mutation() {
        let mut world = World::new();
        let target = world.zone(3, 4, ZoneKind::Residential);
        let mut registry = BuildingRegistry::restore(
            BuildingIdAllocator::from_next_id(u64::MAX).expect("valid"),
            [],
            &world.map,
            &world.roads,
        )
        .expect("empty registry restores");
        let before = registry.clone();

        assert_eq!(
            registry.insert_new(target, residential(), &world.map, &world.roads),
            Err(BuildingRegistryError::Id(BuildingIdError::Exhausted))
        );
        assert_eq!(registry, before);
    }

    #[test]
    fn snapshot_and_restore_round_trips_records_and_allocator() {
        let mut world = World::new();
        let a = world.zone(2, 4, ZoneKind::Residential);
        let b = world.zone(6, 6, ZoneKind::Commercial);
        let mut registry = BuildingRegistry::default();
        registry
            .insert_new(b, commercial(), &world.map, &world.roads)
            .expect("insert");
        registry
            .insert_new(a, residential(), &world.map, &world.roads)
            .expect("insert");
        registry.remove(b);

        let mut restored = BuildingRegistry::restore(
            registry.allocator(),
            registry.iter().copied().collect::<Vec<_>>(),
            &world.map,
            &world.roads,
        )
        .expect("snapshot restores");
        assert_eq!(restored, registry);

        let next_live = registry
            .insert_new(b, commercial(), &world.map, &world.roads)
            .expect("insert");
        let next_restored = restored
            .insert_new(b, commercial(), &world.map, &world.roads)
            .expect("insert");
        assert_eq!(next_live, next_restored);
        assert_eq!(next_live.get(), 3);
    }

    #[test]
    fn restore_rejects_inconsistent_records() {
        let mut world = World::new();
        let a = world.zone(2, 4, ZoneKind::Residential);
        let b = world.zone(3, 4, ZoneKind::Residential);
        let mut registry = BuildingRegistry::default();
        registry
            .insert_new(a, residential(), &world.map, &world.roads)
            .expect("insert");
        registry
            .insert_new(b, residential(), &world.map, &world.roads)
            .expect("insert");
        let allocator = registry.allocator();
        let [first, second]: [BuildingRecord; 2] = registry
            .iter()
            .copied()
            .collect::<Vec<_>>()
            .try_into()
            .expect("two records");

        let same_lot = BuildingRecord {
            lot: first.lot,
            ..second
        };
        assert_eq!(
            BuildingRegistry::restore(allocator, [first, same_lot], &world.map, &world.roads),
            Err(BuildingRegistryError::DuplicateLot(first.lot))
        );
        let same_id = BuildingRecord {
            id: first.id,
            ..second
        };
        assert_eq!(
            BuildingRegistry::restore(allocator, [first, same_id], &world.map, &world.roads),
            Err(BuildingRegistryError::DuplicateBuildingId(first.id))
        );
        let wrong_zone = BuildingRecord {
            state: commercial(),
            ..first
        };
        assert_eq!(
            BuildingRegistry::restore(allocator, [wrong_zone], &world.map, &world.roads),
            Err(BuildingRegistryError::ZoneMismatch {
                zone: ZoneKind::Residential,
                kind: BuildingKind::Commercial,
            })
        );
        assert_eq!(
            BuildingRegistry::restore(
                BuildingIdAllocator::from_next_id(2).expect("valid"),
                [first, second],
                &world.map,
                &world.roads
            ),
            Err(BuildingRegistryError::IdNotIssued(second.id))
        );
        let overfull = BuildingRecord {
            state: BuildingState {
                residents: 99,
                ..first.state
            },
            ..first
        };
        assert_eq!(
            BuildingRegistry::restore(allocator, [overfull], &world.map, &world.roads),
            Err(BuildingRegistryError::InvalidState(
                BuildingStateError::ResidentsExceedCapacity
            ))
        );
    }

    #[test]
    fn removing_road_frontage_does_not_touch_an_existing_building() {
        let mut world = World::new();
        let target = world.zone(3, 4, ZoneKind::Residential);
        let mut registry = BuildingRegistry::default();
        let id = registry
            .insert_new(target, residential(), &world.map, &world.roads)
            .expect("insert");

        world
            .roads
            .remove_segment(&mut world.map, tile(1, 5), tile(8, 5))
            .expect("segment removable");

        assert_eq!(target.zone(&world.map), Ok(ZoneKind::Residential));
        assert_eq!(registry.get(target).map(|record| record.id), Some(id));
        assert_eq!(
            target.developable_zone(&world.map, &world.roads),
            Err(LotError::NoRoadFrontage)
        );
        let restored = BuildingRegistry::restore(
            registry.allocator(),
            registry.iter().copied(),
            &world.map,
            &world.roads,
        )
        .expect("established buildings remain restorable after frontage loss");
        assert_eq!(restored, registry);
    }

    #[test]
    fn remove_by_id_updates_both_indices_atomically() {
        let mut world = World::new();
        let lot = world.zone(4, 4, ZoneKind::Residential);
        let mut registry = BuildingRegistry::default();
        let id = registry
            .insert_new(lot, residential(), &world.map, &world.roads)
            .unwrap();

        assert!(registry.has_consistent_indices());
        let removed = registry.remove_by_id(id).unwrap();
        assert_eq!(removed.id, id);
        assert!(registry.is_empty());
        assert!(registry.find(id).is_none());
        assert!(registry.has_consistent_indices());
        assert!(registry.remove_by_id(id).is_none());
        assert!(registry.has_consistent_indices());
    }
}
