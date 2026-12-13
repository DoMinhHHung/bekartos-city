# P03-T02A Commit 1 — Road Profile Catalog (domain only)

Status: Commit 1 delivered the domain catalog and validation. Commit 2 integration and migration are recorded in P03-T02A-commit2-profile-migration-note.md.

## Domain contract

| Type | Role |
|------|------|
| `RoadProfileId(u16)` | Stable ID; `0` invalid; 1–24 never reused |
| `LaneLayout` | Motor-vehicle lanes only (`MAX_LANES_PER_DIRECTION = 8`) |
| `TransitWay` | Tram tracks (`MAX_TRAM_TRACKS = 4`), separate from motor lanes |
| `BusLaneAllocation` | Explicit forward/reverse bus-lane counts |
| `RoadCrossSectionMm` | Independent mm components; total = checked sum |
| `RoadAccessPolicy` | private, service, bus, delivery, bicycle, pedestrians, tram + zoning frontage |
| `RoadFeatureSet` | SIDEWALK, WIDE_SIDEWALK, PARKING, BIKE_LANE, BUS_LANE, TRAM_TRACKS, MEDIAN, GRASS/TREE_VERGE, SOUND_BARRIER |
| `RoadProfileCatalog` | Immutable built-in catalog; deterministic lookup/iteration |

Pedestrian class policy: built-in profiles **forbid** private vehicles, service, and delivery.

Existing `RoadType` / `RoadGraph` are unchanged in this commit.

## Legacy mapping (cost preserved)

| Legacy `RoadType` | Profile ID | Name | Cost / tile (minor units) |
|-------------------|------------|------|---------------------------|
| `Local` | **6** | Small Two-Lane Two-Way | **15_000** |
| `Collector` | **8** | Medium Four-Lane Two-Way | **15_000** |

Matches `ROAD_COST_PER_TILE_MINOR_UNITS`. No second cost source.

## Dimension ranges (mm)

Zero means “component absent”. When non-zero (or required by lanes/tracks/features), values must fall in:

| Component | Min | Max |
|-----------|-----|-----|
| Motor lane width (per lane) | 2_500 | 4_500 |
| Tram track width (per track) | 2_000 | 4_000 |
| Pedestrian path width | 1_000 | 12_000 |
| Sidewalk (per side) | 1_000 | 4_000 |
| Parking (per side) | 1_800 | 3_000 |
| Bicycle lane (per side) | 1_000 | 2_500 |
| Shoulder (per side) | 500 | 4_000 |
| Median | 500 | 6_000 |
| Verge (per side) | 500 | 6_000 |

`pedestrian_path_width_mm` is only valid on `RoadClass::Pedestrian`. Non-zero values on motor/transit motor profiles are rejected.

Cross-section construction (`cs`) and `component_sum` both use **checked** multiply/add. Overflow → panic (const) / `CrossSectionOverflow` (runtime).

## Built-in profiles (complete)

Legend — Motor: F+R; Bus: F+R allocation; Access flags: P=private V, S=service, B=bus, D=delivery, C=bicycle, W=walk, T=tram, Z=zoning frontage.

### 1–5 Local / alley

| ID | Name | Class | Surface | Motor | Transit | Bus | Features | Access P S B D C W T Z | Cost |
|----|------|-------|---------|-------|---------|-----|----------|------------------------|------|
| 1 | Dirt Local Two-Way | Small | Dirt | 1+1 | — | 0+0 | none | Y Y Y Y Y Y N Y | 5_000 |
| 2 | Gravel Local Two-Way | Small | Gravel | 1+1 | — | 0+0 | none | Y Y Y Y Y Y N Y | 8_000 |
| 3 | Gravel One-Way | Small | Gravel | 1+0 | — | 0+0 | none | Y Y Y Y Y Y N Y | 6_000 |
| 4 | Alley Two-Way | Small | Asphalt | 1+1 | — | 0+0 | none | Y Y N Y Y Y N Y | 10_000 |
| 5 | One-Way Alley | Small | Asphalt | 1+0 | — | 0+0 | none | Y Y N Y Y Y N Y | 8_000 |

Cross-section (mm) 1–3: motor_lane=3500×count; no sides.  
4: motor_lane=3000×2. 5: motor_lane=4000×1.

### 6–10 Small / medium (incl. legacy)

| ID | Name | Class | Surface | Motor | Features | Access | Cost |
|----|------|-------|---------|-------|----------|--------|------|
| **6** | **Small Two-Lane Two-Way** | Small | Asphalt | 1+1 | SIDEWALK | full+Z | **15_000** |
| 7 | Small Two-Lane One-Way | Small | Asphalt | 2+0 | SIDEWALK | full+Z | 15_000 |
| **8** | **Medium Four-Lane Two-Way** | Medium | Asphalt | 2+2 | SIDEWALK+MEDIAN | full+Z | **15_000** |
| 9 | Medium Asymmetric 3+1 | Medium | Asphalt | 3+1 | SIDEWALK+MEDIAN | full+Z | 15_000 |
| 10 | Medium Asymmetric 3+2 | Medium | Asphalt | 3+2 | SIDEWALK+MEDIAN | full+Z | 15_000 |

Cross-section 6–7: motor 3500×2, sidewalk L/R 1500.  
8–9: motor 3500×4, sidewalk 1500×2, median 2000.  
10: motor 3500×5, sidewalk 1500×2, median 2000.

### 11–13 Large

| ID | Name | Motor | Features | Cost |
|----|------|-------|----------|------|
| 11 | Large Six-Lane Two-Way | 3+3 | SIDEWALK+WIDE_SIDEWALK+MEDIAN | 45_000 |
| 12 | Large Asymmetric 4+2 | 4+2 | same | 45_000 |
| 13 | Large Asymmetric 5+2 | 5+2 | same | 52_000 |

Cross-section: motor 3500×N, sidewalk L/R 2500, median 3000. Access: full+Z.

### 14–20 Highway

| ID | Name | Motor | Features | Access | Cost |
|----|------|-------|----------|--------|------|
| 14 | Highway Two-Lane | 1+1 | SOUND_BARRIER | highway, Z=no | 60_000 |
| 15 | Highway Three-Lane | 2+1 | SOUND_BARRIER+MEDIAN | same | 75_000 |
| 16 | Highway Four-Lane | 2+2 | same | same | 90_000 |
| 17 | Highway Six-Lane | 3+3 | same | same | 120_000 |
| 18 | Highway Asymmetric 3+2 | 3+2 | same | same | 105_000 |
| 19 | Highway Asymmetric 4+2 | 4+2 | same | same | 120_000 |
| 20 | Highway Asymmetric 5+2 | 5+2 | same | same | 135_000 |

Cross-section: motor 3500×N, shoulder L/R 2000, median 2000 (or 3000 for six-lane variants). **Shoulders are not part of motor carriageway width.**

### 21–24 Pedestrian / transit

| ID | Name | Class | Motor | Transit | Bus | Features | Access | Cost |
|----|------|-------|-------|---------|-----|----------|--------|------|
| 21 | Pedestrian Path | Pedestrian | 0 | — | — | none | walk+bike+Z; no P/S/D/B/T | 2_000 |
| 22 | Pedestrian Street | Pedestrian | 0 | — | — | SIDEWALK+WIDE | same | 12_000 |
| 23 | Bus/Service-Only | Transit | 1+1 | — | **1+1** | SIDEWALK+BUS_LANE | S+B+D+W; no P/C/T/Z | 22_000 |
| 24 | Tram-Only Alignment | Transit | **0** | **tram×2** | — | TRAM_TRACKS+SIDEWALK | W+T; no P/S/B/D/C/Z | 35_000 |

21: pedestrian_path=2000.  
22: sidewalk L/R 2500.  
23: motor 3500×2, sidewalk 1500×2.  
24: tram_track=2900×2, sidewalk 1500×2; motor width 0.

## Validation summary

- ID non-zero; catalog duplicate IDs rejected via `validate_profiles`.
- Lane/tram counts within maxima.
- Motor width positive iff motor lanes > 0; tram width positive iff tracks > 0.
- Dimension ranges (table above); feature↔dimension↔access consistency.
- Unknown feature bits rejected.
- Cross-section total matches checked component sum.
- Highway: no zoning frontage; no dirt/gravel surface.
- Pedestrian: no private/service/delivery.
- Bus lanes require non-empty allocation within motor lane counts + bus access.

## Out of scope

`roads.rs`, simulation, client, graph placement, budget, zoning application, curves, meshes, tools, structures.
