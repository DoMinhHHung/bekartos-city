# Product Scope and Reference Analysis

Date: 2026-12-07  
This is Bekartos-City's product direction, not a commitment to reproduce either reference game feature-for-feature. DLC, patches, platform editions, and mods can alter the feature set of the reference games.

## 1. Product pillars

1. Approachable city planning: roads, zoning, growth, public services, and budget are understandable.
2. Depth with purpose: add complexity only when the player can see and act on its consequences.
3. Stable performance: profile before increasing map size, entity counts, or simulation fidelity.
4. One simulation core: local single-player and multiplayer share the same state-transition rules.
5. Cross-platform interaction: desktop first; browser and touch constraints considered early.

## 2. Cities: Skylines comparison

| Area | Cities: Skylines (2015) | Cities: Skylines II (2023) | Bekartos-City decision |
|---|---|---|---|
| Core loop | Roads, R/C/I zoning, services, budget, population milestones; readable and approachable | Familiar loop with more interacting simulation layers | MVP follows CS1 clarity; layer complexity only after the loop works |
| Zoning | Clear base-game residential, commercial, industrial categories | More density choices and mixed-use options | MVP R/C/I; density and mixed-use after building growth |
| Map | Fixed tile unlock model; expansion depends on edition/content | Larger expandable map design | 64x64 test tiles only; chunking and world-size growth after profiling |
| Road tools | Strong basic road drawing/network planning; advanced flexibility often came from later content/mods | More flexible road construction and detailed road/lane options | MVP connected straight road graph; curves, elevation, lane rules later |
| Traffic | Route-based agents with simulation/presentation simplifications and LOD | More route-choice factors and involved traffic behavior | MVP graph routing + aggregate traffic; no per-citizen route calculation each frame |
| Citizens | Citizen agents contribute to city activity and trips | Richer life-cycle and route-choice simulation | MVP aggregate households, residents, jobs, demand; representative agents later |
| Services | Legible city-wide coverage/capacity model | More detailed district/service interactions | MVP a few capacity/coverage services; districts and upgrades later |
| Economy | Relatively approachable taxes, costs, and production relationships | More interconnected jobs, resources, production, and trade | MVP transparent income/expense model; supply chains later |
| Progression | Population milestones unlock city improvements | Milestones plus development-point choices | MVP population milestones; compact tech tree later |
| Utilities | Power, water, sewage, waste are recognizable systems | More detailed network/service interactions | MVP coverage/capacity abstraction before detailed pipes/wires |
| Districts | District policies create local identity | More detailed district control and service assignment | Add after base city management is stable |
| Weather/disasters | Some weather/season features depend on content | Weather/seasons more integrated into simulation | Defer gameplay-affecting weather and disasters |
| UI/overlays | Diagnostic overlays support city management | More layers and deeper management views | MVP population, jobs, budget, service, traffic; no dashboard without a decision |
| Modding | Mature creator ecosystem | Newer/evolving content platform | Data-driven assets where cheap; public mod API deferred |
| Performance | Mature baseline; large modded cities still demanding | More ambitious simulation and historically higher hardware pressure | Profile and LOD from the start; never copy reference game city-size numbers as unmeasured targets |

## 3. What to simulate vs approximate

Explicit early simulation:
- Road connectivity and valid road access to lots.
- Building capacity/occupancy and aggregate residents/jobs.
- Construction cost, tax revenue, recurring service cost, budget ledger.
- Service capacity/coverage.
- Command validation and authoritative state changes.

Approximate initially:
- Population demand, household/business growth, utilities coverage, distant traffic flow, and service demand.
- Use aggregate values for areas outside the player's immediate attention.

Do not implement for first MVP:
- Individual daily schedules for every citizen.
- Full global commodity market and deep production chains.
- Detailed vehicle physics and lane-by-lane microscopic traffic.
- Gameplay-destroying disasters, a public scripting API, DLC marketplace, or peer-to-peer online state.

## 4. First playable city slice

A player should:
1. Start a map and place a connected basic road network.
2. Zone valid residential, commercial, and industrial lots.
3. See buildings develop and aggregate population/jobs change.
4. Understand a budget and at least one meaningful service constraint.
5. Make a budget/infrastructure decision and see its consequence.
6. Save and reload without losing authoritative data.

MVP exit criteria: a repeatable planning -> growth -> budget/service loop; reliable versioned save/load; no blocker/critical defects; measured performance on named reference hardware. Multiplayer is a later vertical slice and should not block the first single-player MVP.

## 5. Feature priority

**Must:** map/camera input, road graph, R/C/I zoning, road-access validation, basic building growth, aggregate residents/jobs, minimal time, budget/tax/build cost, one useful service constraint, key overlays, save/load.

**Should:** traffic-flow visualization, service overlays, population milestones, extra services, simple districts, accessible UI scale.

**Could:** mixed-use/density, district policies, transit/freight, weather, deeper trade, content packs/modding tools.

**Won't for MVP:** CS2-level agents/economy, detailed pipe/wire/vehicle simulation, persistent shared online cities, monetization/DLC architecture.

## 6. Map-size decision

64 x 64 means tiles, not chunks. At 16 m per tile, the sample canvas spans 1.024 km per side. This is for coordinate, selection, rendering, and placement prototypes—not a final world-size or performance promise.

Future direction:
- Keep world and chunk coordinates independent.
- Spike 16 x 16 tile chunks.
- Track dirty chunks and rebuild only changed/visible data.
- Add streaming/spatial indexes only when profiling shows a need.
- Increase world size only after CPU, GPU, and memory baselines are recorded.

## 7. Success signals

Measure time to first connected road/zone, invalid-placement clarity, whether players can diagnose slow growth, budget/service consequence clarity, save/load reliability, and frame/tick time at declared workloads. Do not set FPS or population targets until they are measured on named hardware.
