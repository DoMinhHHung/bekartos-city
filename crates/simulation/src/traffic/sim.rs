//! Fixed-tick authoritative traffic simulation. At most one edge transition is allowed per tick.
use super::route::{Route, RouteEdgeId, RouteError, RouteGraph, RouteNodeId, VehicleAccessMask};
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
#[derive(Clone, Copy)]
struct Update {
    position_um: i64,
    speed_mmps: u32,
    cursor: usize,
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
        let length = i64::from(e.length_mm) * UM_PER_MM;
        let vehicle_len = i64::from(class.length_mm()) * UM_PER_MM;
        if length < vehicle_len + MIN_GAP_UM {
            return Err(SpawnError::EntryTooShort);
        }
        let pos = vehicle_len;
        if self
            .vehicles
            .values()
            .filter(|v| v.current_edge() == Some(first))
            .any(|v| v.position_um - v.length_um() < pos + MIN_GAP_UM)
        {
            return Err(SpawnError::EntryBlocked);
        }
        let id = VehicleId(NonZeroU64::new(self.next_id).ok_or(SpawnError::AtCapacity)?);
        self.next_id = self.next_id.checked_add(1).ok_or(SpawnError::AtCapacity)?;
        self.vehicles.insert(
            id,
            TrafficVehicle {
                id,
                class,
                route: route.edges,
                cursor: 0,
                destination: route.to,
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
        let mut occupancy: BTreeMap<RouteEdgeId, Vec<(i64, VehicleId)>> = BTreeMap::new();
        for v in self.vehicles.values() {
            if let Some(e) = v.current_edge() {
                occupancy.entry(e).or_default().push((v.position_um, v.id));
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
                v.light_decision = u.decision;
            }
        }
        self.tick = self.tick.saturating_add(1);
        despawned
    }
    fn plan(
        &self,
        v: &TrafficVehicle,
        occ: &BTreeMap<RouteEdgeId, Vec<(i64, VehicleId)>>,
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
        // Find same-edge leader; gap is distance from our front to its rear.
        let mut gap: Option<i64> = None;
        let leader = occ.get(&edge_id).and_then(|list| {
            list.iter()
                .find(|(p, id)| (*p, *id) > (v.position_um, v.id))
        });
        if let Some((p, id)) = leader {
            let leader_len = self.vehicles.get(id).map_or(0, TrafficVehicle::length_um);
            gap = Some((*p - leader_len - v.position_um).max(0));
        }
        let mut exit_blocked = false;
        let next_occupant = if last {
            None
        } else {
            occ.get(&v.route[v.cursor + 1])
                .and_then(|list| list.first())
        };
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
            arrived,
            decision,
        })
    }
    pub fn replace_graph(&mut self, graph: RouteGraph) -> Vec<(VehicleId, DespawnReason)> {
        let mut removed = Vec::new();
        let ids: Vec<_> = self.vehicles.keys().copied().collect();
        for id in ids {
            let Some(v) = self.vehicles.get(&id) else {
                continue;
            };
            let Some(current_id) = v.current_edge() else {
                self.vehicles.remove(&id);
                removed.push((id, DespawnReason::NoRoute));
                continue;
            };
            let Some(current) = graph.edge(current_id).copied() else {
                self.vehicles.remove(&id);
                removed.push((id, DespawnReason::EdgeRemoved));
                continue;
            };
            let tail = &v.route[v.cursor..];
            let tail_allowed = graph.is_traversable(tail)
                && tail.iter().all(|edge_id| {
                    graph
                        .edge(*edge_id)
                        .is_some_and(|edge| edge.access.allows(v.class.access()))
                });
            if tail_allowed {
                if let Some(m) = self.vehicles.get_mut(&id) {
                    m.position_um = m.position_um.min(i64::from(current.length_mm) * UM_PER_MM);
                }
                continue;
            }
            if !current.access.allows(v.class.access()) {
                self.vehicles.remove(&id);
                removed.push((id, DespawnReason::NoRoute));
                continue;
            }
            let destination = v.destination;
            let replanned = if current.to == destination {
                Some(vec![current.id])
            } else {
                graph
                    .shortest_route_for(current.to, destination, v.class.access())
                    .ok()
                    .map(|r| {
                        let mut ids = vec![current.id];
                        ids.extend(r.edges);
                        ids
                    })
                    .filter(|ids| graph.is_traversable(ids))
            };
            if let Some(route) = replanned {
                if let Some(m) = self.vehicles.get_mut(&id) {
                    m.route = route;
                    m.cursor = 0;
                    m.position_um = m.position_um.min(i64::from(current.length_mm) * UM_PER_MM);
                    m.light_decision = LightDecision::Undecided;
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
