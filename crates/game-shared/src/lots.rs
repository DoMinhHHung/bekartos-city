use serde::{Deserialize, Serialize};

use crate::{MapResource, RoadGraph, TileCoord, ZoneKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LotId(TileCoord);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LotError {
    OutOfBounds,
    RoadOccupied,
    NotZoned,
    NoRoadFrontage,
}

impl LotId {
    pub const fn from_tile(tile: TileCoord) -> Self {
        Self(tile)
    }

    pub const fn tile(self) -> TileCoord {
        self.0
    }

    pub fn zone(self, map: &MapResource) -> Result<ZoneKind, LotError> {
        let tile = map.tile(self.0).ok_or(LotError::OutOfBounds)?;
        if tile.has_road {
            return Err(LotError::RoadOccupied);
        }
        if tile.zone == ZoneKind::None {
            return Err(LotError::NotZoned);
        }
        Ok(tile.zone)
    }

    #[deprecated(note = "use has_road_frontage_for with the requested zone")]
    pub fn has_road_frontage(self, roads: &RoadGraph) -> bool {
        roads.has_road_frontage_for(self.0, ZoneKind::Residential)
    }

    pub fn has_road_frontage_for(self, roads: &RoadGraph, zone: ZoneKind) -> bool {
        roads.has_road_frontage_for(self.0, zone)
    }

    pub fn developable_zone(
        self,
        map: &MapResource,
        roads: &RoadGraph,
    ) -> Result<ZoneKind, LotError> {
        if roads.has_road_tile(self.0) {
            return Err(LotError::RoadOccupied);
        }
        let zone = self.zone(map)?;
        if !self.has_road_frontage_for(roads, zone) {
            return Err(LotError::NoRoadFrontage);
        }
        Ok(zone)
    }

    pub fn developable_zone_with_geometry(
        self,
        map: &MapResource,
        roads: &RoadGraph,
        geometry: &crate::RoadGeometryNetwork,
    ) -> Result<ZoneKind, LotError> {
        if roads.has_road_tile(self.0) || geometry.has_road_tile(self.0) {
            return Err(LotError::RoadOccupied);
        }
        let zone = self.zone(map)?;
        if !roads.has_road_frontage_for(self.0, zone)
            && !geometry.has_frontage_for(self.0, zone)
        {
            return Err(LotError::NoRoadFrontage);
        }
        Ok(zone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RoadType;

    fn tile(x: i32, y: i32) -> TileCoord {
        TileCoord { x, y }
    }

    fn map_with_zone(width: usize, height: usize, at: TileCoord, zone: ZoneKind) -> MapResource {
        let mut map = MapResource::new(width, height, 16.0);
        map.get_mut(at).expect("tile in bounds").zone = zone;
        map
    }

    fn add_road(map: &mut MapResource, roads: &mut RoadGraph, start: TileCoord, end: TileCoord) {
        let plan = roads
            .plan_segment(map, start, end, RoadType::Local)
            .expect("road should validate");
        roads
            .apply_segment(map, plan)
            .expect("validated road plan should apply");
    }

    #[test]
    fn same_tile_coordinate_produces_the_same_lot_id() {
        assert_eq!(LotId::from_tile(tile(3, 7)), LotId::from_tile(tile(3, 7)));
        assert_ne!(LotId::from_tile(tile(3, 7)), LotId::from_tile(tile(7, 3)));
        assert_eq!(LotId::from_tile(tile(3, 7)).tile(), tile(3, 7));
    }

    #[test]
    fn development_requires_frontage_for_the_lots_stored_zone() {
        let position = tile(4, 4);
        let lot = LotId::from_tile(position);
        let mut map = map_with_zone(10, 10, position, ZoneKind::Residential);
        let mut roads = RoadGraph::default();
        let plan = roads
            .plan_profile_segment(
                &map,
                tile(2, 3),
                tile(6, 3),
                crate::profile_ids::PEDESTRIAN_PATH,
            )
            .expect("path should validate");
        roads.apply_segment(&mut map, plan).expect("place path");

        assert_eq!(
            lot.developable_zone(&map, &roads),
            Ok(ZoneKind::Residential)
        );

        // A previously zoned lot can retain its zone after the neighboring road changes.
        map.get_mut(position).expect("lot tile").zone = ZoneKind::Commercial;
        assert_eq!(lot.zone(&map), Ok(ZoneKind::Commercial));
        assert_eq!(
            lot.developable_zone(&map, &roads),
            Err(LotError::NoRoadFrontage)
        );
    }

    #[test]
    fn lot_id_does_not_depend_on_row_major_map_index() {
        let narrow = MapResource::new(8, 8, 16.0);
        let wide = MapResource::new(20, 8, 16.0);
        let coordinate = tile(5, 4);

        assert_ne!(narrow.index_of(coordinate), wide.index_of(coordinate));
        assert_eq!(LotId::from_tile(coordinate).tile(), coordinate);

        let a = LotId::from_tile(tile(1, 5));
        let b = LotId::from_tile(tile(2, 0));
        assert_eq!(a.cmp(&b), a.tile().cmp(&b.tile()));
    }

    #[test]
    fn same_lot_resolves_across_maps_of_different_width() {
        let coordinate = tile(5, 4);
        let lot = LotId::from_tile(coordinate);
        let narrow = map_with_zone(8, 8, coordinate, ZoneKind::Residential);
        let wide = map_with_zone(20, 8, coordinate, ZoneKind::Residential);

        assert_eq!(lot.zone(&narrow), Ok(ZoneKind::Residential));
        assert_eq!(lot.zone(&wide), Ok(ZoneKind::Residential));
    }

    #[test]
    fn unzoned_tile_is_not_a_lot() {
        let map = MapResource::new(8, 8, 16.0);
        assert_eq!(
            LotId::from_tile(tile(2, 2)).zone(&map),
            Err(LotError::NotZoned)
        );
    }

    #[test]
    fn zoned_tile_resolves_to_its_zone() {
        for zone in [
            ZoneKind::Residential,
            ZoneKind::Commercial,
            ZoneKind::Industrial,
        ] {
            let map = map_with_zone(8, 8, tile(2, 2), zone);
            assert_eq!(LotId::from_tile(tile(2, 2)).zone(&map), Ok(zone));
        }
    }

    #[test]
    fn road_occupied_tile_is_not_developable() {
        let mut map = MapResource::new(8, 8, 16.0);
        let mut roads = RoadGraph::default();
        add_road(&mut map, &mut roads, tile(1, 3), tile(5, 3));

        let lot = LotId::from_tile(tile(3, 3));
        assert_eq!(lot.zone(&map), Err(LotError::RoadOccupied));
        assert_eq!(
            lot.developable_zone(&map, &roads),
            Err(LotError::RoadOccupied)
        );
    }

    #[test]
    fn road_graph_occupation_is_rejected_when_tile_flag_is_stale() {
        let mut map = MapResource::new(8, 8, 16.0);
        let mut roads = RoadGraph::default();
        add_road(&mut map, &mut roads, tile(1, 3), tile(5, 3));
        let target = tile(3, 3);
        {
            let mut data = map.get_mut(target).expect("resident road tile");
            data.has_road = false;
            data.zone = ZoneKind::Residential;
        }

        let lot = LotId::from_tile(target);
        assert_eq!(lot.zone(&map), Ok(ZoneKind::Residential));
        assert_eq!(
            lot.developable_zone(&map, &roads),
            Err(LotError::RoadOccupied)
        );
    }

    #[test]
    fn out_of_bounds_coordinates_are_rejected() {
        let map = MapResource::new(8, 8, 16.0);
        let roads = RoadGraph::default();
        for coordinate in [
            tile(-1, 0),
            tile(0, -1),
            tile(8, 0),
            tile(0, 8),
            tile(i32::MIN, i32::MAX),
        ] {
            let lot = LotId::from_tile(coordinate);
            assert_eq!(lot.zone(&map), Err(LotError::OutOfBounds));
            assert_eq!(
                lot.developable_zone(&map, &roads),
                Err(LotError::OutOfBounds)
            );
        }
    }

    #[test]
    fn road_frontage_uses_cardinal_adjacency_only() {
        let lot_tile = tile(4, 4);
        let lot = LotId::from_tile(lot_tile);

        for diagonal in [tile(3, 3), tile(5, 3), tile(3, 5), tile(5, 5)] {
            let mut map = map_with_zone(10, 10, lot_tile, ZoneKind::Residential);
            let mut roads = RoadGraph::default();
            add_road(&mut map, &mut roads, diagonal, diagonal_neighbor(diagonal));
            assert!(
                !lot.has_road_frontage_for(&roads, ZoneKind::Residential),
                "diagonal {diagonal:?}"
            );
            assert_eq!(
                lot.developable_zone(&map, &roads),
                Err(LotError::NoRoadFrontage)
            );
        }

        for cardinal in [tile(3, 4), tile(5, 4), tile(4, 3), tile(4, 5)] {
            let mut map = map_with_zone(10, 10, lot_tile, ZoneKind::Residential);
            let mut roads = RoadGraph::default();
            add_road(&mut map, &mut roads, cardinal, cardinal_extension(cardinal));
            assert!(
                lot.has_road_frontage_for(&roads, ZoneKind::Residential),
                "cardinal {cardinal:?}"
            );
            assert_eq!(
                lot.developable_zone(&map, &roads),
                Ok(ZoneKind::Residential)
            );
        }
    }

    fn diagonal_neighbor(diagonal: TileCoord) -> TileCoord {
        if diagonal.x < 4 {
            tile(diagonal.x - 1, diagonal.y)
        } else {
            tile(diagonal.x + 1, diagonal.y)
        }
    }

    fn cardinal_extension(cardinal: TileCoord) -> TileCoord {
        match (cardinal.x - 4, cardinal.y - 4) {
            (-1, 0) | (1, 0) => tile(cardinal.x, cardinal.y + 1),
            (0, -1) | (0, 1) => tile(cardinal.x + 1, cardinal.y),
            _ => unreachable!("cardinal neighbor must be one tile from lot"),
        }
    }

    #[test]
    fn existing_lot_stays_a_lot_when_frontage_is_removed() {
        let lot_tile = tile(4, 4);
        let lot = LotId::from_tile(lot_tile);
        let mut map = map_with_zone(10, 10, lot_tile, ZoneKind::Commercial);
        let mut roads = RoadGraph::default();
        add_road(&mut map, &mut roads, tile(2, 5), tile(6, 5));
        assert_eq!(lot.developable_zone(&map, &roads), Ok(ZoneKind::Commercial));

        roads
            .remove_segment(&mut map, tile(2, 5), tile(6, 5))
            .expect("segment should be removable");

        assert_eq!(lot.zone(&map), Ok(ZoneKind::Commercial));
        assert_eq!(
            lot.developable_zone(&map, &roads),
            Err(LotError::NoRoadFrontage)
        );
    }
}
