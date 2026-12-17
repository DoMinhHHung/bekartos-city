use bevy::prelude::Vec3;
use game_shared::{
    MapResource, ROAD_GEOMETRY_QUANTA_PER_TILE, RoadPolyline, RoadProfileCatalog, RoadProfileId,
};

#[cfg(test)]
use game_shared::{RoadPoint, TileCoord, profile_ids};

use super::builder::{
    BuildOptions, CpuRoadMeshLayers, MapCoordContext, RoadMeshError, build_road_mesh_layers,
};

#[derive(Clone, Debug)]
pub struct RoadPreviewGeometry {
    pub layers: CpuRoadMeshLayers,
    pub origin: Vec3,
}

#[cfg(test)]
pub fn build_local_road_preview(
    map: &MapResource,
    start: TileCoord,
    end: TileCoord,
) -> Result<RoadPreviewGeometry, RoadMeshError> {
    if start == end || map.tile_center(start).is_none() || map.tile_center(end).is_none() {
        return Err(RoadMeshError::DegenerateSegment);
    }
    let polyline = RoadPolyline::new(vec![RoadPoint::from_tile(start), RoadPoint::from_tile(end)])
        .map_err(|_| RoadMeshError::DegenerateSegment)?;

    build_road_preview_polyline(map, &polyline, profile_ids::SMALL_TWO_LANE_TWO_WAY, start)
}

#[cfg(test)]
pub fn build_road_preview_polyline(
    map: &MapResource,
    polyline: &RoadPolyline,
    profile_id: RoadProfileId,
    anchor: TileCoord,
) -> Result<RoadPreviewGeometry, RoadMeshError> {
    let center = map
        .tile_center(anchor)
        .ok_or(RoadMeshError::InvalidOptions)?;
    let point = RoadPoint::from_tile(anchor);
    if polyline.points().first().copied() != Some(point) {
        return Err(RoadMeshError::InvalidOptions);
    }
    let q = ROAD_GEOMETRY_QUANTA_PER_TILE;
    let origin_qx = point
        .x()
        .checked_add(q / 2)
        .ok_or(RoadMeshError::ArithmeticOverflow)?;
    let origin_qy = point
        .y()
        .checked_add(q / 2)
        .ok_or(RoadMeshError::ArithmeticOverflow)?;
    let coords = MapCoordContext::infinite(map.tile_size_meters)
        .with_chunk_origin_quanta(origin_qx, origin_qy);
    let profile = RoadProfileCatalog::builtin()
        .get(profile_id)
        .ok_or(RoadMeshError::InvalidProfile)?;
    let mut options = BuildOptions::default();
    options.surface_height += 0.005;
    options.marking_height += 0.005;
    let layers = build_road_mesh_layers(polyline, profile, coords, options)?;

    Ok(RoadPreviewGeometry {
        layers,
        origin: Vec3::new(center.x, 0.0, -center.y),
    })
}

/// Builds a profile preview anchored to the first fixed-point centerline point.
///
/// Unlike the tile-anchored helper, this supports quantized junction positions
/// that are not exactly tile-aligned while retaining the finite-map origin offset.
pub fn build_road_preview_polyline_at_start(
    map: &MapResource,
    polyline: &RoadPolyline,
    profile_id: RoadProfileId,
) -> Result<RoadPreviewGeometry, RoadMeshError> {
    let point = polyline
        .points()
        .first()
        .copied()
        .ok_or(RoadMeshError::EmptyPolyline)?;
    let tile_size = map.tile_size_meters as f64;
    if !tile_size.is_finite() || tile_size <= 0.0 {
        return Err(RoadMeshError::InvalidOptions);
    }

    let (offset_x, offset_y) = map.bounds.map_or((0.0, 0.0), |bounds| {
        (
            bounds.width_tiles as f64 * 0.5,
            bounds.height_tiles as f64 * 0.5,
        )
    });
    let quanta = ROAD_GEOMETRY_QUANTA_PER_TILE as f64;
    let world_x = (point.x() as f64 / quanta + 0.5 - offset_x) * tile_size;
    let world_y = (point.y() as f64 / quanta + 0.5 - offset_y) * tile_size;
    if !world_x.is_finite() || !world_y.is_finite() {
        return Err(RoadMeshError::NonFiniteOutput);
    }
    if map
        .world_to_tile(bevy::prelude::Vec2::new(world_x as f32, world_y as f32))
        .is_none()
    {
        return Err(RoadMeshError::InvalidOptions);
    }

    let origin_qx = point
        .x()
        .checked_add(ROAD_GEOMETRY_QUANTA_PER_TILE / 2)
        .ok_or(RoadMeshError::ArithmeticOverflow)?;
    let origin_qy = point
        .y()
        .checked_add(ROAD_GEOMETRY_QUANTA_PER_TILE / 2)
        .ok_or(RoadMeshError::ArithmeticOverflow)?;
    let coords = MapCoordContext::infinite(map.tile_size_meters)
        .with_chunk_origin_quanta(origin_qx, origin_qy);
    let profile = RoadProfileCatalog::builtin()
        .get(profile_id)
        .ok_or(RoadMeshError::InvalidProfile)?;
    let mut options = BuildOptions::default();
    options.surface_height += 0.005;
    options.marking_height += 0.005;
    let layers = build_road_mesh_layers(polyline, profile, coords, options)?;

    Ok(RoadPreviewGeometry {
        layers,
        origin: Vec3::new(world_x as f32, 0.0, -world_y as f32),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::{RoadGeometryNetwork, RoadGraph};

    #[test]
    fn local_preview_uses_the_profile_mesh_and_finite_map_origin_once() {
        let map = MapResource::new(64, 32, 16.0);
        let start = TileCoord { x: 15, y: 8 };
        let end = TileCoord { x: 17, y: 8 };
        let preview = build_local_road_preview(&map, start, end).unwrap();
        let center = map.tile_center(start).unwrap();

        assert!((preview.origin.x - center.x).abs() < 1e-5);
        assert!((preview.origin.z + center.y).abs() < 1e-5);
        assert!(!preview.layers.surface.indices.is_empty());
        assert!(!preview.layers.lane_markings.indices.is_empty());
        assert!(
            preview
                .layers
                .surface
                .positions
                .iter()
                .all(|point| point[1] >= 0.125)
        );
        assert!(
            preview
                .layers
                .lane_markings
                .positions
                .iter()
                .all(|point| point[1] >= 0.135 - 1e-5)
        );
        assert!(
            preview
                .layers
                .surface
                .positions
                .iter()
                .all(|point| point.iter().all(|value| value.is_finite()))
        );
        let max_x = preview
            .layers
            .surface
            .positions
            .iter()
            .map(|point| point[0])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(max_x > map.tile_size_meters * 1.5);
    }

    #[test]
    fn preview_root_matches_camera_ground_coordinates_for_positive_and_negative_map_y() {
        let map = MapResource::new(64, 32, 16.0);
        for anchor in [TileCoord { x: 8, y: 4 }, TileCoord { x: 8, y: 24 }] {
            let preview =
                build_local_road_preview(&map, anchor, TileCoord { x: 10, y: anchor.y }).unwrap();
            let center = map.tile_center(anchor).unwrap();
            assert!((preview.origin.x - center.x).abs() < 1e-5);
            assert!((preview.origin.z + center.y).abs() < 1e-5);
        }
    }

    #[test]
    fn reversed_drag_keeps_geometry_anchored_to_its_start_tile() {
        let map = MapResource::new(64, 32, 16.0);
        let forward =
            build_local_road_preview(&map, TileCoord { x: 8, y: 8 }, TileCoord { x: 10, y: 8 })
                .unwrap();
        let reverse =
            build_local_road_preview(&map, TileCoord { x: 10, y: 8 }, TileCoord { x: 8, y: 8 })
                .unwrap();
        let forward_max = forward
            .layers
            .surface
            .positions
            .iter()
            .map(|point| point[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let reverse_min = reverse
            .layers
            .surface
            .positions
            .iter()
            .map(|point| point[0])
            .fold(f32::INFINITY, f32::min);

        assert!(forward_max > 30.0);
        assert!(reverse_min < -30.0);
        assert_ne!(forward.origin, reverse.origin);
    }

    #[test]
    fn zero_length_and_out_of_bounds_previews_fail_closed() {
        let map = MapResource::new(32, 32, 16.0);
        let tile = TileCoord { x: 3, y: 4 };
        assert!(build_local_road_preview(&map, tile, tile).is_err());
        assert!(build_local_road_preview(&map, tile, TileCoord { x: 40, y: 4 }).is_err());
    }

    #[test]
    fn preview_rejects_an_anchor_that_does_not_match_its_first_point() {
        let map = MapResource::new(32, 32, 16.0);
        let polyline = RoadPolyline::new(vec![
            RoadPoint::from_tile(TileCoord { x: 4, y: 8 }),
            RoadPoint::from_tile(TileCoord { x: 8, y: 8 }),
        ])
        .unwrap();

        assert!(
            build_road_preview_polyline(
                &map,
                &polyline,
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
                TileCoord { x: 5, y: 8 },
            )
            .is_err()
        );
    }

    #[test]
    fn stored_curved_centerline_uses_the_same_preview_builder() {
        let map = MapResource::new(64, 32, 16.0);
        let mut roads = RoadGraph::default();
        let mut network = RoadGeometryNetwork::default();
        let segment_id = roads.reserve_segment_id().unwrap();
        let curve = game_shared::RoadCurve::quadratic(
            RoadPoint::from_tile(TileCoord { x: 15, y: 8 }),
            RoadPoint::new(16 * 256, 8 * 256 + 64).unwrap(),
            RoadPoint::from_tile(TileCoord { x: 17, y: 8 }),
        )
        .unwrap();
        let plan = network
            .prepare_add(
                &map,
                &roads,
                segment_id,
                curve,
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        network.commit_add(&map, &roads, plan).unwrap();

        let record = network.segments().next().unwrap();
        assert!(record.centerline().points().len() > 2);
        let preview = build_road_preview_polyline(
            &map,
            record.centerline(),
            record.profile_id(),
            TileCoord { x: 15, y: 8 },
        )
        .unwrap();
        assert!(!preview.layers.surface.indices.is_empty());
    }

    #[test]
    fn tile_aligned_road_preview_anchor_matches_map_tile_center() {
        let map = MapResource::new(64, 32, 16.0);
        let start = TileCoord { x: 12, y: 9 };
        let end = TileCoord { x: 16, y: 9 };
        let centerline = RoadPolyline::new(vec![
            RoadPoint::from_tile(start),
            RoadPoint::from_tile(end),
        ])
        .unwrap();

        let preview = build_road_preview_polyline_at_start(
            &map,
            &centerline,
            profile_ids::SMALL_TWO_LANE_TWO_WAY,
        )
        .unwrap();
        let expected = map.tile_center(start).unwrap();

        assert!((preview.origin.x - expected.x).abs() < 1e-4);
        assert!((preview.origin.z + expected.y).abs() < 1e-4);
    }

    #[test]
    fn arbitrary_quantized_start_preview_preserves_finite_map_origin() {
        let map = MapResource::new(64, 32, 16.0);
        let start = RoadPoint::new(4 * 256 + 64, 8 * 256 + 128).unwrap();
        let end = RoadPoint::new(8 * 256 + 64, 8 * 256 + 128).unwrap();
        let line = RoadPolyline::new(vec![start, end]).unwrap();

        let preview =
            build_road_preview_polyline_at_start(&map, &line, profile_ids::SMALL_TWO_LANE_TWO_WAY)
                .unwrap();

        let expected_x = (4.25 + 0.5 - 32.0) * map.tile_size_meters;
        let expected_y = (8.5 + 0.5 - 16.0) * map.tile_size_meters;
        assert!((preview.origin.x - expected_x).abs() < 1e-4);
        assert!((preview.origin.z + expected_y).abs() < 1e-4);
        assert!(!preview.layers.surface.indices.is_empty());
    }
}
