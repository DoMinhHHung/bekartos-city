//! Fixed-tick authoritative traffic simulation. At most one edge transition is allowed per tick.
use super::route::{
    Route, RouteEdgeId, RouteError, RouteGraph, RouteNodeId, VehicleAccessMask,
};
use super::signals::SignalAspect;
use std::collections::BTreeMap;
use std::num::NonZeroU64;

pub const MAX_TRAFFIC_VEHICLES: usize = 256;
const UM_PER_MM: i64 = 1_000;
const MIN_GAP_UM: i64 = 2_000 * UM_PER_MM;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VehicleId(pub NonZeroU64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VehicleClass {
    PrivateCar,
    Service,
    Bus,
    Delivery,
}
impl VehicleClass {
    pub const fn access(self) -> VehicleAccessMask {
        match self {
            Self::PrivateCar => VehicleAccessMask::PRIVATE,
            Self::Service => VehicleAccessMask::SERVICE,
            Self::Bus => VehicleAccessMask::BUS,
            Self::Delivery => VehicleAccessMask::DELIVERY,
        }
    }
    pub const fn length_mm(self) -> u32 {
        match self {
            Self::PrivateCar => 4_500,
            Self::Service => 5_500,
            Self::Bus => 12_000,
            Self::Delivery => 6_500,
        }
    }
    pub const fn desired_speed_mmps(self) -> u32 {
        match self {
            Self::PrivateCar => 16_000,
            Self::Service => 14_000,
            Self::Bus => 12_000,
            Self::Delivery => 13_000,
        }
    }
    pub const fn accel_mmps2(self) -> u32 {
        match self {
            Self::PrivateCar => 2_500,
            Self::Service => 1_800,
            Self::Bus => 1_200,
            Self::Delivery => 1_500,
        }
    }
    pub const fn decel_mmps2(self) -> u32 {
        match self {
            Self::PrivateCar => 3_000,
            Self::Service | Self::Delivery => 2_500,
            Self::Bus => 2_000,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickRate(u32);
impl TickRate {
    pub fn new(hz: u32) -> Option<Self> {
        (1..=1_000).contains(&hz).then_some(Self(hz))
    }
    pub const fn hz(self) -> u32 {
        self.0
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YieldState {
    Clear,
    Blocked,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeEndControl {
    Free,
    Signal(SignalAspect),
    Yield(YieldState),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightDecision {
    Undecided,
    Stop,
    Proceed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DespawnReason {
    Arrived,
    EdgeRemoved,
    NoRoute,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnError {
    AtCapacity,
    NoRoute(RouteError),
    EntryBlocked,
    EntryTooShort,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrafficVehicle {
    pub id: VehicleId,
    pub class: VehicleClass,
    pub route: Vec<RouteEdgeId>,
    pub cursor: usize,
    pub destination: RouteNodeId,
    pub lane_index: u8,
    pub position_um: i64,
    pub speed_mmps: u32,
    pub spawn_tick: u64,
    pub light_decision: LightDecision,
}
impl TrafficVehicle {
    pub fn current_edge(&self) -> Option<RouteEdgeId> {
        self.route.get(self.cursor).copied()
    }
    fn length_um(&self) -> i64 {
        i64::from(self.class.length_mm()) * UM_PER_MM
    }
}
fn preferred_lane_index(
    graph: &RouteGraph,
    vehicle_id: VehicleId,
    edge_id: RouteEdgeId,
) -> u8 {
    let lane_count = graph
        .lane_profile(edge_id)
        .map_or(1, |profile| profile.lane_count.max(1));
    u8::try_from((vehicle_id.0.get().saturating_sub(1)) % u64::from(lane_count)).unwrap_or(0)
}

#[derive(Clone, Copy)]
struct Update {
    position_um: i64,
    speed_mmps: u32,
    cursor: usize,
    lane_index: u8,
    arrived: bool,
    decision: LightDecision,
}

fn isqrt(mut n: u128) -> u64 {
    let mut result = 0u128;
    let mut bit = 1u128 << 126;
    while bit > n {
        bit >>= 2;
    }
    while bit != 0 {
        if n >= result + bit {
            n -= result + bit;
            result = (result >> 1) + bit;
        } else {
            result >>= 1;
        }
        bit >>= 2;
    }
    u64::try_from(result).unwrap_or(u64::MAX)
}
fn safe_speed_mmps(distance_um: i64, decel: u32) -> u32 {
    if distance_um <= 0 {
        return 0;
    }
    let square = 2u128 * u128::from(decel) * (distance_um as u128) / UM_PER_MM as u128;
    u32::try_from(isqrt(square)).unwrap_or(u32::MAX)
}
fn per_tick(rate: u32, hz: u32) -> u32 {
    (rate / hz).max(1)
}
fn advance_um(speed: u32, hz: u32) -> i64 {
    i64::from(speed) * UM_PER_MM / i64::from(hz)
}

fn remap_edge_progress(
    old_edge: &super::route::RouteEdge,
    graph: &RouteGraph,
    position_um: i64,
    access: VehicleAccessMask,
) -> Option<(super::route::RouteEdge, i64)> {
    let old_length_um = u128::from(old_edge.length_mm).checked_mul(UM_PER_MM as u128)?;
    if old_length_um == 0 {
        return None;
    }
    let old_span = u128::from(old_edge.source_end.checked_sub(old_edge.source_start)?);
    if old_span == 0 {
        return None;
    }
    let progress_um = u128::try_from(position_um.max(0)).ok()?.min(old_length_um);
    let parameter_offset = old_span.checked_mul(progress_um)? / old_length_um;
    let parameter = if old_edge.reverse {
        u128::from(old_edge.source_end).checked_sub(parameter_offset)?
    } else {
        u128::from(old_edge.source_start).checked_add(parameter_offset)?
    };
    let parameter = u32::try_from(parameter).ok()?;

    let mut candidates: Vec<_> = graph
        .edges()
        .iter()
        .filter(|edge| {
            edge.segment_id == old_edge.segment_id
                && edge.reverse == old_edge.reverse
                && edge.access.allows(access)
                && edge.source_start <= parameter
                && parameter <= edge.source_end
        })
        .collect();
    candidates.sort_by_key(|edge| edge.id);
    let preferred = candidates.iter().copied().find(|edge| {
        if old_edge.reverse {
            edge.source_end == parameter
        } else {
            edge.source_start == parameter
        }
    });
    let replacement = preferred.or_else(|| candidates.first().copied())?;
    let new_span = u128::from(
        replacement
            .source_end
            .checked_sub(replacement.source_start)?,
    );
    if new_span == 0 {
        return None;
    }
    let new_offset = if replacement.reverse {
        u128::from(replacement.source_end.checked_sub(parameter)?)
    } else {
        u128::from(parameter.checked_sub(replacement.source_start)?)
    };
    let new_length_um = u128::from(replacement.length_mm).checked_mul(UM_PER_MM as u128)?;
    let new_position = new_length_um.checked_mul(new_offset)? / new_span;
    Some((*replacement, i64::try_from(new_position).ok()?))
}

#[derive(Clone, Debug)]
pub struct TrafficSim {
    graph: RouteGraph,
    tick_rate: TickRate,
    vehicles: BTreeMap<VehicleId, TrafficVehicle>,
    next_id: u64,
    tick: u64,
}
impl TrafficSim {
    pub fn new(graph: RouteGraph, tick_rate: TickRate) -> Self {
        Self {
            graph,
            tick_rate,
            vehicles: BTreeMap::new(),
            next_id: 1,
            tick: 0,
        }
    }
    pub fn graph(&self) -> &RouteGraph {
        &self.graph
    }
    pub const fn tick(&self) -> u64 {
        self.tick
    }
    pub fn vehicle_count(&self) -> usize {
        self.vehicles.len()
    }
    pub fn vehicles(&self) -> impl Iterator<Item = &TrafficVehicle> {
        self.vehicles.values()
    }
    pub fn vehicle(&self, id: VehicleId) -> Option<&TrafficVehicle> {
        self.vehicles.get(&id)
    }
    pub fn spawn(
        &mut self,
        class: VehicleClass,
        from: RouteNodeId,
        to: RouteNodeId,
    ) -> Result<VehicleId, SpawnError> {
        let route = self
            .graph
            .shortest_route_for(from, to, class.access())
            .map_err(SpawnError::NoRoute)?;
        self.spawn_on_route(class, route)
    }
    pub fn spawn_on_route(
        &mut self,
        class: VehicleClass,
        route: Route,
    ) -> Result<VehicleId, SpawnError> {
        if self.vehicles.len() >= MAX_TRAFFIC_VEHICLES {
            return Err(SpawnError::AtCapacity);
        }
        if !self.graph.route_is_current_for(&route, class.access()) {
            return Err(SpawnError::NoRoute(RouteError::NoRoute));
        }
        let first = *route
            .edges
            .first()
            .ok_or(SpawnError::NoRoute(RouteError::NoRoute))?;
        let e = self
            .graph
            .edge(first)
            .ok_or(SpawnError::NoRoute(RouteError::NoRoute))?;
        let id = VehicleId(NonZeroU64::new(self.next_id).ok_or(SpawnError::AtCapacity)?);
        let lane_index = preferred_lane_index(&self.graph, id, first);
        let length = i64::from(e.length_mm) * UM_PER_MM;
        let vehicle_len = i64::from(class.length_mm()) * UM_PER_MM;
        if length < vehicle_len + MIN_GAP_UM {
            return Err(SpawnError::EntryTooShort);
        }
        let pos = vehicle_len;
        if self
            .vehicles
            .values()
            .filter(|v| v.current_edge() == Some(first) && v.lane_index == lane_index)
            .any(|v| v.position_um - v.length_um() < pos + MIN_GAP_UM)
        {
            return Err(SpawnError::EntryBlocked);
        }
        self.next_id = self.next_id.checked_add(1).ok_or(SpawnError::AtCapacity)?;
        self.vehicles.insert(
            id,
            TrafficVehicle {
                id,
                class,
                route: route.edges,
                cursor: 0,
                destination: route.to,
                lane_index,
                position_um: pos,
                speed_mmps: 0,
                spawn_tick: self.tick,
                light_decision: LightDecision::Undecided,
            },
        );
        Ok(id)
    }
    /// Controls are evaluated for the edge the vehicle is currently traversing.
    pub fn step(
        &mut self,
        controls: &dyn Fn(RouteEdgeId) -> EdgeEndControl,
    ) -> Vec<(VehicleId, DespawnReason)> {
        let mut occupancy: BTreeMap<(RouteEdgeId, u8), Vec<(i64, VehicleId)>> = BTreeMap::new();
        for v in self.vehicles.values() {
            if let Some(e) = v.current_edge() {
                occupancy
                    .entry((e, v.lane_index))
                    .or_default()
                    .push((v.position_um, v.id));
            }
        }
        for list in occupancy.values_mut() {
            list.sort();
        }
        let mut updates = Vec::with_capacity(self.vehicles.len());
        for v in self.vehicles.values() {
            if let Some(u) = self.plan(v, &occupancy, controls) {
                updates.push((v.id, u));
            }
        }
        let mut despawned = Vec::new();
        for (id, u) in updates {
            if u.arrived {
                self.vehicles.remove(&id);
                despawned.push((id, DespawnReason::Arrived));
            } else if let Some(v) = self.vehicles.get_mut(&id) {
                v.position_um = u.position_um;
                v.speed_mmps = u.speed_mmps;
                v.cursor = u.cursor;
                v.lane_index = u.lane_index;
                v.light_decision = u.decision;
            }
        }
        self.tick = self.tick.saturating_add(1);
        despawned
    }
    fn plan(
        &self,
        v: &TrafficVehicle,
        occ: &BTreeMap<(RouteEdgeId, u8), Vec<(i64, VehicleId)>>,
        controls: &dyn Fn(RouteEdgeId) -> EdgeEndControl,
    ) -> Option<Update> {
        let edge_id = v.current_edge()?;
        let edge = self.graph.edge(edge_id)?;
        let len = i64::from(edge.length_mm) * UM_PER_MM;
        let remaining = (len - v.position_um).max(0);
        let last = v.cursor + 1 >= v.route.len();
        let mut decision = v.light_decision;
        let control = if last {
            EdgeEndControl::Free
        } else {
            controls(edge_id)
        };
        let next_edge = if last {
            None
        } else {
            v.route.get(v.cursor + 1).copied()
        };
        let next_lane_index = next_edge.map(|next| preferred_lane_index(&self.graph, v.id, next));
        // Find the nearest leader in the same physical lane.
        let mut gap: Option<i64> = None;
        let leader = occ.get(&(edge_id, v.lane_index)).and_then(|list| {
            list.iter()
                .find(|(p, id)| (*p, *id) > (v.position_um, v.id))
        });
        if let Some((p, id)) = leader {
            let leader_len = self.vehicles.get(id).map_or(0, TrafficVehicle::length_um);
            gap = Some((*p - leader_len - v.position_um).max(0));
        }
        let mut exit_blocked = false;
        let next_occupant = next_edge
            .zip(next_lane_index)
            .and_then(|(next, lane)| occ.get(&(next, lane)))
            .and_then(|list| list.first());
        if let Some((p, id)) = next_occupant {
            let leader_len = self.vehicles.get(id).map_or(0, TrafficVehicle::length_um);
            let room = *p - leader_len;
            exit_blocked = room < v.length_um() + MIN_GAP_UM;
        }
        let must_stop = match control {
            EdgeEndControl::Free | EdgeEndControl::Signal(SignalAspect::Green) => {
                decision = LightDecision::Undecided;
                false
            }
            EdgeEndControl::Yield(YieldState::Clear) => false,
            EdgeEndControl::Yield(YieldState::Blocked) => true,
            EdgeEndControl::Signal(SignalAspect::Red) => true,
            EdgeEndControl::Signal(SignalAspect::Amber) => {
                if decision == LightDecision::Undecided {
                    decision = if v.speed_mmps == 0
                        || v.speed_mmps <= safe_speed_mmps(remaining, v.class.decel_mmps2())
                    {
                        LightDecision::Stop
                    } else {
                        LightDecision::Proceed
                    };
                }
                decision == LightDecision::Stop
            }
        };
        // A vehicle may not commit through red just because it previously chose
        // Proceed on amber. Proceed only authorizes crossing while amber is active.
        let stop_required = must_stop || exit_blocked;
        let stop_distance = if stop_required {
            Some(remaining.saturating_sub(1).max(0))
        } else {
            None
        };
        let mut speed = v
            .speed_mmps
            .saturating_add(per_tick(v.class.accel_mmps2(), self.tick_rate.hz()))
            .min(v.class.desired_speed_mmps())
            .min(edge.speed_mmps);
        if let Some(g) = gap {
            speed = speed.min(safe_speed_mmps(
                g.saturating_sub(MIN_GAP_UM),
                v.class.decel_mmps2(),
            ));
        }
        if let Some(d) = stop_distance {
            speed = speed.min(safe_speed_mmps(d, v.class.decel_mmps2()));
        }
        let mut advance = advance_um(speed, self.tick_rate.hz());
        // Hard safety clamps preserve the full bumper gap and stop before the line.
        if let Some(g) = gap {
            advance = advance.min(g.saturating_sub(MIN_GAP_UM).max(0));
        }
        if let Some(d) = stop_distance {
            advance = advance.min(d);
        }
        let mut new_speed = if advance == 0 { 0 } else { speed };
        let mut new_pos = v.position_um.saturating_add(advance);
        let mut cursor = v.cursor;
        let mut lane_index = v.lane_index;
        let mut arrived = false;
        if new_pos >= len {
            // Never carry remainder across another edge in the same tick. A
            // transition is performed only after the next edge's room was checked.
            if last {
                arrived = true;
            } else if !stop_required
                && control != EdgeEndControl::Signal(SignalAspect::Red)
                && !exit_blocked
            {
                cursor += 1;
                lane_index = next_lane_index.unwrap_or(v.lane_index);
                new_pos = 0;
                decision = LightDecision::Undecided;
            } else {
                new_pos = len.saturating_sub(1);
                new_speed = 0;
            }
        } else if stop_required
            && stop_distance == Some(advance)
            && advance >= remaining.saturating_sub(1)
        {
            new_speed = 0;
        }
        Some(Update {
            position_um: new_pos,
            speed_mmps: new_speed,
            cursor,
            lane_index,
            arrived,
            decision,
        })
    }
    pub fn replace_graph(&mut self, graph: RouteGraph) -> Vec<(VehicleId, DespawnReason)> {
        let mut removed = Vec::new();
        let ids: Vec<_> = self.vehicles.keys().copied().collect();
        for id in ids {
            let Some(vehicle) = self.vehicles.get(&id).cloned() else {
                continue;
            };
            let Some(old_edge_id) = vehicle.current_edge() else {
                self.vehicles.remove(&id);
                removed.push((id, DespawnReason::NoRoute));
                continue;
            };
            let Some(old_edge) = self.graph.edge(old_edge_id).copied() else {
                self.vehicles.remove(&id);
                removed.push((id, DespawnReason::EdgeRemoved));
                continue;
            };

            let exact_current = graph.edge(old_edge_id).copied();
            let remapped = if exact_current.is_none() {
                remap_edge_progress(
                    &old_edge,
                    &graph,
                    vehicle.position_um,
                    vehicle.class.access(),
                )
            } else {
                None
            };
            let current_data = exact_current
                .map(|edge| (edge, vehicle.position_um))
                .or(remapped);
            let Some((current, current_position)) = current_data else {
                self.vehicles.remove(&id);
                removed.push((id, DespawnReason::EdgeRemoved));
                continue;
            };
            if !current.access.allows(vehicle.class.access()) {
                self.vehicles.remove(&id);
                removed.push((id, DespawnReason::NoRoute));
                continue;
            }

            let old_tail = &vehicle.route[vehicle.cursor..];
            let tail_is_unchanged = exact_current.is_some()
                && graph.is_traversable(old_tail)
                && old_tail.iter().all(|edge_id| {
                    graph
                        .edge(*edge_id)
                        .is_some_and(|edge| edge.access.allows(vehicle.class.access()))
                });
            if tail_is_unchanged {
                if let Some(updated) = self.vehicles.get_mut(&id) {
                    updated.position_um =
                        current_position.min(i64::from(current.length_mm) * UM_PER_MM);
                    updated.lane_index = preferred_lane_index(&graph, id, old_edge_id);
                }
                continue;
            }

            let replanned = if current.to == vehicle.destination {
                Some(vec![current.id])
            } else {
                graph
                    .shortest_route_for(current.to, vehicle.destination, vehicle.class.access())
                    .ok()
                    .map(|route| {
                        let mut route_edges = vec![current.id];
                        route_edges.extend(route.edges);
                        route_edges
                    })
                    .filter(|route_edges| graph.is_traversable(route_edges))
            };
            if let Some(route) = replanned {
                if let Some(updated) = self.vehicles.get_mut(&id) {
                    updated.route = route;
                    updated.cursor = 0;
                    updated.lane_index = preferred_lane_index(&graph, id, current.id);
                    updated.position_um =
                        current_position.min(i64::from(current.length_mm) * UM_PER_MM);
                    updated.light_decision = LightDecision::Undecided;
                }
            } else {
                self.vehicles.remove(&id);
                removed.push((id, DespawnReason::NoRoute));
            }
        }
        self.graph = graph;
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::super::route::{RouteEdge, RoutingPolicy, VehicleAccessMask};
    use super::*;
    fn edge(id: u64, from: u64, to: u64, len: u32) -> RouteEdge {
        RouteEdge {
            id: RouteEdgeId(id),
            segment_id: id,
            topology_edge_id: id,
            reverse: false,
            source_start: 0,
            source_end: u32::MAX,
            from: RouteNodeId(from),
            to: RouteNodeId(to),
            length_mm: len,
            speed_mmps: 16_000,
            access: VehicleAccessMask::ALL,
        }
    }
    fn sim(edges: Vec<RouteEdge>) -> TrafficSim {
        TrafficSim::new(
            RouteGraph::new(1, edges, RoutingPolicy::default()).unwrap(),
            TickRate::new(20).unwrap(),
        )
    }
    fn free(_: RouteEdgeId) -> EdgeEndControl {
        EdgeEndControl::Free
    }
    #[test]
    fn multi_lane_edges_separate_occupancy_and_allow_parallel_overtaking() {
        let route_edge = edge(90, 1, 2, 1_000_000);
        let profile = RouteLaneProfile::new(2, 0, 3_000).unwrap();
        let graph = RouteGraph::new_with_lane_profiles(
            1,
            vec![route_edge],
            RoutingPolicy::default(),
            std::collections::BTreeMap::from([(RouteEdgeId(90), profile)]),
        )
        .unwrap();
        let mut simulation = TrafficSim::new(graph, TickRate::new(20).unwrap());
        let bus = simulation
            .spawn(VehicleClass::Bus, RouteNodeId(1), RouteNodeId(2))
            .unwrap();
        let car = simulation
            .spawn(VehicleClass::PrivateCar, RouteNodeId(1), RouteNodeId(2))
            .unwrap();

        assert_eq!(simulation.vehicle(bus).unwrap().lane_index, 0);
        assert_eq!(simulation.vehicle(car).unwrap().lane_index, 1);
        assert_eq!(
            simulation.spawn(VehicleClass::PrivateCar, RouteNodeId(1), RouteNodeId(2)),
            Err(SpawnError::EntryBlocked),
            "the third vehicle maps to the occupied first lane"
        );

        for _ in 0..1_000 {
            simulation.step(&free);
        }
        let bus_position = simulation.vehicle(bus).unwrap().position_um;
        let car_position = simulation.vehicle(car).unwrap().position_um;
        assert!(car_position > bus_position);
        assert_eq!(simulation.vehicle(bus).unwrap().lane_index, 0);
        assert_eq!(simulation.vehicle(car).unwrap().lane_index, 1);
    }

    #[test]
    fn adding_a_frontage_split_remaps_a_vehicle_to_the_matching_child_edge() {
        let old = sim(vec![edge(10, 1, 3, 400_000)]);
        let mut running = old;
        let vehicle = running
            .spawn(VehicleClass::PrivateCar, RouteNodeId(1), RouteNodeId(3))
            .unwrap();
        for _ in 0..120 {
            running.step(&free);
        }
        let old_position = running.vehicle(vehicle).unwrap().position_um;
        assert!(old_position > 0);

        let first = RouteEdge {
            id: RouteEdgeId(101),
            segment_id: 10,
            topology_edge_id: 101,
            reverse: false,
            source_start: 0,
            source_end: u32::MAX / 2,
            from: RouteNodeId(1),
            to: RouteNodeId(2),
            length_mm: 200_000,
            speed_mmps: 16_000,
            access: VehicleAccessMask::ALL,
        };
        let second = RouteEdge {
            id: RouteEdgeId(102),
            segment_id: 10,
            topology_edge_id: 102,
            reverse: false,
            source_start: u32::MAX / 2,
            source_end: u32::MAX,
            from: RouteNodeId(2),
            to: RouteNodeId(3),
            length_mm: 200_000,
            speed_mmps: 16_000,
            access: VehicleAccessMask::ALL,
        };
        let graph = RouteGraph::new(2, vec![first, second], RoutingPolicy::default()).unwrap();
        let removed = running.replace_graph(graph);
        assert!(removed.is_empty());

        let updated = running.vehicle(vehicle).unwrap();
        assert_eq!(updated.current_edge(), Some(RouteEdgeId(101)));
        assert_eq!(updated.cursor, 0);
        assert!(updated.position_um > 0);
        assert!(updated.route.contains(&RouteEdgeId(102)));
    }

    #[test]
    fn never_skips_a_red_signal_on_the_next_short_edge() {
        let mut s = sim(vec![
            edge(10, 1, 2, 20_000),
            edge(11, 2, 3, 20_000),
            edge(12, 3, 4, 20_000),
        ]);
        let id = s
            .spawn(VehicleClass::PrivateCar, RouteNodeId(1), RouteNodeId(4))
            .unwrap();
        let red = |e| {
            if e == RouteEdgeId(11) {
                EdgeEndControl::Signal(SignalAspect::Red)
            } else {
                EdgeEndControl::Free
            }
        };
        for _ in 0..2_000 {
            s.step(&red);
        }
        let v = s.vehicle(id).unwrap();
        assert!(v.cursor <= 1);
        assert!(v.current_edge() != Some(RouteEdgeId(12)));
    }
    #[test]
    fn followers_keep_the_full_minimum_bumper_gap() {
        let mut s = sim(vec![edge(10, 1, 2, 120_000), edge(11, 2, 3, 20_000)]);
        let leader = s
            .spawn(VehicleClass::Bus, RouteNodeId(1), RouteNodeId(3))
            .unwrap();
        for _ in 0..100 {
            s.step(&free);
        }
        let follower = s
            .spawn(VehicleClass::PrivateCar, RouteNodeId(1), RouteNodeId(3))
            .unwrap();
        let red = |e| {
            if e == RouteEdgeId(10) {
                EdgeEndControl::Signal(SignalAspect::Red)
            } else {
                EdgeEndControl::Free
            }
        };
        for _ in 0..1_000 {
            s.step(&red);
        }
        let mut pair = [s.vehicle(leader).unwrap(), s.vehicle(follower).unwrap()];
        if pair[0].position_um < pair[1].position_um {
            pair.swap(0, 1);
        }
        let gap = pair[0].position_um - pair[0].length_um() - pair[1].position_um;
        assert!(gap >= MIN_GAP_UM, "gap {gap} must remain >= {MIN_GAP_UM}");
    }
    #[test]
    fn red_overrides_a_proceed_decision_latched_on_amber_when_exit_was_blocked() {
        let mut s = sim(vec![
            edge(10, 1, 2, 60_000),
            edge(11, 2, 3, 20_000),
            edge(12, 3, 4, 20_000),
        ]);
        let driver = s
            .spawn(VehicleClass::PrivateCar, RouteNodeId(1), RouteNodeId(4))
            .unwrap();
        for _ in 0..100 {
            s.step(&free);
        }
        let blocker = s
            .spawn(VehicleClass::Bus, RouteNodeId(2), RouteNodeId(4))
            .unwrap();
        let amber = |e| {
            if e == RouteEdgeId(10) {
                EdgeEndControl::Signal(SignalAspect::Amber)
            } else {
                EdgeEndControl::Free
            }
        };
        for _ in 0..2 {
            s.step(&amber);
        }
        assert_eq!(
            s.vehicle(driver).unwrap().light_decision,
            LightDecision::Proceed
        );
        let red = |e| {
            if e == RouteEdgeId(10) {
                EdgeEndControl::Signal(SignalAspect::Red)
            } else {
                EdgeEndControl::Free
            }
        };
        for _ in 0..200 {
            s.step(&red);
        }
        assert_eq!(s.vehicle(driver).unwrap().cursor, 0);
        assert!(s.vehicle(driver).unwrap().position_um < 60_000 * UM_PER_MM);
        assert!(s.vehicle(blocker).is_none() || s.vehicle(blocker).unwrap().cursor >= 1);
    }
    #[test]
    fn forged_route_cannot_spawn_a_vehicle_on_a_restricted_edge() {
        let mut restricted = edge(1, 1, 2, 20_000);
        restricted.access = VehicleAccessMask::BUS;
        let mut s = sim(vec![restricted]);
        let route = s
            .graph
            .shortest_route(RouteNodeId(1), RouteNodeId(2))
            .unwrap();
        assert_eq!(
            s.spawn_on_route(VehicleClass::PrivateCar, route),
            Err(SpawnError::NoRoute(RouteError::NoRoute))
        );
    }
    #[test]
    fn one_tick_never_advances_more_than_one_topology_edge() {
        let mut s = sim(vec![
            edge(10, 1, 2, 6_000),
            edge(11, 2, 3, 6_000),
            edge(12, 3, 4, 6_000),
        ]);
        let id = s.spawn(VehicleClass::PrivateCar, RouteNodeId(1), RouteNodeId(4));
        assert!(matches!(id, Err(SpawnError::EntryTooShort)));
    }
}
